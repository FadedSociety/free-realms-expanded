"""Compile a filmed route, then drive and record an already open private Studio test fight.

python -I studio/replay.py compile studio/routes/cracked-claw.json plan.json
python -I studio/replay.py run plan.json TAKE --run LAB/runs/client-baseline-... --instance PRIVATE --pid PID

PRIVATE contains 1.json and content/. Requires the lab's native.lock, --lua-probe,
WinDrive-Dpi.ps1 and FFmpeg with gfxcapture. Start standing at the entrance inside
the instance. The runner never focuses a window, teleports, or edits player data.
Open review.json, the original recording and take.mp4 in Studio > Replay.
"""
import argparse
import contextlib
import ctypes
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import sys
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT.parents[1] / 'scripts'))
from lua_bridge import Bridge

# Measured in the native client: 8 m/s forward, 725 ms per radian with A/D.
TURN = 725
WALK = 125


def load(path):
    return json.loads(path.read_bytes())


def live_save(path):
    """An open can race character_store's atomic replacement on Windows."""
    for attempt in range(4):
        try:
            data = path.read_bytes()
            break
        except PermissionError:
            if attempt == 3:
                raise
            time.sleep(.025)
    # Release the file before decoding so the host can publish the next generation.
    return json.loads(data)


def vector(value, size):
    return isinstance(value, list) and len(value) == size and all(
        type(x) in (int, float) and math.isfinite(x) for x in value)


def bearing(x, z, target):
    return math.atan2(target[0] - x, target[-1] - z)


def turn_ms(start, end):
    return round(math.remainder(end - start, math.tau) * TURN)


def combat_inputs(point):
    # Holding 1 sends a single attack on this client. Use discrete keypresses;
    # leave the recast interval clear on either side of a filmed second-slot cast.
    duration = point.get('attack', 0)
    special = point.get('super_ms')
    if special is not None and (type(special) is not int or not 0 <= special < duration):
        raise ValueError(f"{point['name']}: super_ms must fall inside the attack")
    times = []
    for ms in range(0, duration, 700):
        if special is None or abs(ms - special) >= 650:
            times.append([ms, '1'])
    if special is not None:
        times.append([special, '2'])
    return sorted(times)


def compile_route(route, content):
    fight = route['fight']
    if type(fight) is not int or fight <= 0 or not 1 <= route['fps'] <= 240:
        raise ValueError('Expected a positive fight id and 1–240 fps')
    zoom = route.get('minimap_zoom')
    if zoom is not None and (type(zoom) is not int or not 75 <= zoom <= 300):
        raise ValueError('Expected a minimap zoom of 75–300 percent')
    raw = (content / 'fights' / f'{fight}.json').read_bytes()
    scene = json.loads(raw)
    actors = sorted(scene['actors'])  # Fight::roster places BTreeMap named actors before waves.
    if scene['id'] != fight or not route['steps'] or not route['video']:
        raise ValueError('Missing route, reference or matching fight')
    x, y, z = scene['place']['arrive']
    heading = bearing(0, 0, scene['place']['heading'])
    previous = -1
    legs = []
    for point in route['steps']:
        name, at = point['name'], point['at']
        if not name or not vector(at, 3) or not 0 <= point['t'] <= 1100 or point['t'] <= previous:
            raise ValueError(f'{name}: need [x,y,z] and strictly increasing reference seconds')
        for key in ('pause', 'attack'):
            if type(point.get(key, 0)) is not int or not 0 <= point.get(key, 0) <= 15000:
                raise ValueError(f'{name}: {key} must be 0–15000 ms')
        if 'look' in point and not vector(point['look'], 2):
            raise ValueError(f'{name}: look must be [x,z]')
        if 'box' in point or 'count' in point:
            box = point.get('box')
            if not vector(box, 6) or any(a >= b for a, b in zip(box[:3], box[3:])) or not point.get('count'):
                raise ValueError(f'{name}: expected min/max XYZ and counts by kind')
            for kind, n in point['count'].items():
                if kind not in scene['kinds'] or type(n) is not int or n < 1:
                    raise ValueError(f'{name}: invalid expected count for {kind}')
        distance = math.hypot(at[0] - x, at[2] - z)
        if distance > 30 or previous < 0 and math.dist(at, (x, y, z)) > 3:
            raise ValueError(f'{name}: start at the entrance and keep legs under 30 m')
        aim = bearing(x, z, at) if distance else heading
        leg = dict(point, frame=round(point['t'] * route['fps']), turn_ms=turn_ms(heading, aim),
                   walk_ms=round(distance * WALK), heading=aim, inputs=combat_inputs(point))
        x, y, z = at
        heading = bearing(x, z, point['look']) if 'look' in point else aim
        if 'clear' in point and (point['clear'] not in ('target', 'exit') or 'track' not in point):
            raise ValueError(f'{name}: clear requires a tracked target and either target or exit')
        if 'track' in point:
            if not leg['inputs'] and not point.get('clear'):
                raise ValueError(f'{name}: tracking needs a recorded attack')
            leg['target'] = actors.index(point['track'])
        elif 'target' in point:
            raise ValueError(f'{name}: a target slot requires a tracked actor')
        if 'slot' in point and 'use' not in point:
            raise ValueError(f'{name}: a slot requires an interaction')
        if 'use' in point:
            slot = actors.index(point['use'])
            if math.dist(at, scene['actors'][point['use']]['at']) > 7:
                raise ValueError(f'{name}: interaction is outside the route')
            leg['slot'] = slot
        legs.append(leg)
        previous = point['t']
    return {'video': route['video'], 'fps': route['fps'], 'fight': fight, 'profile': route['profile'],
            'source': route['source'], 'weapon': route.get('weapon'), 'minimap_zoom': zoom,
            'sha256': hashlib.sha256(raw).hexdigest(), 'legs': legs}


def target_position(active, slot):
    """Resolve only a live, named actor. Nearby drops can share its screen position."""
    save = active['run_save']
    if save['lives'][slot] != 1:
        return None
    guid = 0x4647000000000000 | (save['fight'] << 8) | (slot + 1)
    return next((enemy['position'] for enemy in active['enemies'] if enemy['guid'] == guid), None)


def inspect_pack(scene, active, box):
    """Measure the initial live roster, not counts inferred from the authored route."""
    actors = sorted(scene['actors'])
    base = 0x4647000000000000 | (scene['id'] << 8)
    counts, placed = {}, []
    for enemy in active['enemies']:
        i = enemy['guid'] - base - 1
        if not 0 <= i < len(actors) or active['run_save']['lives'][i] != 1:
            continue
        pos = enemy['position']
        if all(lo <= v < hi for lo, v, hi in zip(box[:3], pos, box[3:])):
            key = actors[i]
            kind = scene['actors'][key]['definition']
            counts[kind] = counts.get(kind, 0) + 1
            placed.append([key, *pos])
    return counts, placed


class Client:
    def __init__(self, args):
        run = args.run.resolve()
        lab = run.parent.parent
        self.lock = lab / 'autopilot/native.lock'
        self.instance = args.instance.resolve()
        self.pid = args.pid
        if run.parent.name != 'runs' or not run.name.startswith('client-baseline-'):
            raise ValueError('A private baseline run is required')
        self.user = ctypes.WinDLL('user32')
        self.hwnd = self.user.GetForegroundWindow()
        self.guard()
        kernel = ctypes.WinDLL('kernel32')
        kernel.OpenProcess.restype = ctypes.c_void_p
        proc = ctypes.c_void_p(kernel.OpenProcess(4096, False, args.pid))
        if not proc.value:
            raise RuntimeError('Cannot identify the test process')
        try:
            path = ctypes.create_unicode_buffer(32768)
            size = ctypes.c_ulong(len(path))
            if not kernel.QueryFullProcessImageNameW(proc, 0, path, ctypes.byref(size)) or not os.path.samefile(
                    path.value, run / 'client/FreeRealms.exe'):
                raise RuntimeError('Foreground process does not belong to this run')
        finally:
            kernel.CloseHandle(proc)
        self.driver = lab / 'tools/WinDrive-Dpi.ps1'
        self.run = run

    def guard(self):
        pid = ctypes.c_ulong()
        self.user.GetWindowThreadProcessId(self.hwnd, ctypes.byref(pid))
        if not self.hwnd or self.user.GetForegroundWindow() != self.hwnd or pid.value != self.pid:
            raise RuntimeError('Lost foreground; stopped without refocusing')
        if not self.lock.read_text().strip().endswith(' ' + self.instance.name):
            raise RuntimeError('Lost private native lock')

    @contextlib.contextmanager
    def controls(self):
        with Bridge(self.run, timeout=3, poll=.015) as self.bridge, subprocess.Popen(
                ['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', self.driver,
                 '-Proc', str(self.pid)], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True) as self.keys:
            if self.keys.stdout.readline().strip() != 'ready window':
                raise RuntimeError('WinDrive did not find the test window')
            yield

    @contextlib.contextmanager
    def minimap(self, zoom):
        if zoom is None:
            yield
            return
        self.guard()
        result = self.bridge.request('minimap', zoom=zoom)
        if not result.get('ok'):
            raise RuntimeError(f"Cannot match minimap: {result.get('error')}")
        try:
            yield
        finally:
            self.guard()
            restored = self.bridge.request('minimap', zoom=result['previous'])
            if not restored.get('ok'):
                raise RuntimeError(f"Cannot restore minimap: {restored.get('error')}")

    def hold(self, key, ms):
        self.guard()
        if self.recorder.poll() is not None:
            raise RuntimeError('Window capture stopped')
        print(f'hold {ord(key)} {ms}', file=self.keys.stdin, flush=True)
        if self.keys.stdout.readline().strip() != 'ok':
            raise RuntimeError('Input refused by WinDrive')

    def pose(self):
        self.guard()
        state = self.bridge.request('state')
        if not state.get('ok') or not vector(state.get('position'), 3) or 'heading' not in state:
            raise RuntimeError('No live pose from --lua-probe')
        return state['position'], state['heading']

    def active(self):
        state = live_save(self.instance / '1.json')['gameplay']
        active = state['encounter'].get('active')
        if not active or active['encounter_id'] != self.fight:
            raise RuntimeError('Not in the requested fight')
        if state['encounter']['player_health'] == 0 or active['run_save']['knockouts']:
            raise RuntimeError('Knocked out; restart at the entrance for a clean comparison')
        inventory = state['inventory']
        self.coins = inventory['coins']
        if self.weapon:
            item = next((e['item_id'] for e in inventory['equipment']
                         if e['profile_id'] == state['profiles']['active'] and e['slot'] == 7), None)
            if not any(i['id'] == item and i['definition_id'] == self.weapon for i in inventory['items']):
                raise RuntimeError(f'Equip reference weapon {self.weapon} before replay')
        return active, state['profiles']['active']

    def turn(self, ms):
        if abs(ms) > 29:
            self.hold('A' if ms > 0 else 'D', max(45, abs(ms)))

    def walk(self, leg):
        dest = leg['at']
        for attempt in range(4):
            self.active()
            pos, yaw = self.pose()
            distance = math.hypot(dest[0] - pos[0], dest[2] - pos[2])
            if distance <= (1.6 if 'use' in leg else 2.8) and abs(dest[1] - pos[1]) < 3:
                break
            if distance > 34 or attempt == 3:
                raise RuntimeError(f"{leg['name']}: off path at {pos}, wanted {dest}")
            target = bearing(pos[0], pos[2], dest)
            # Follow the compiled line, correcting lateral error and combat-induced turns.
            turn = turn_ms(yaw, target)
            duration = round(distance * WALK)
            if not attempt:
                if abs(turn - leg['turn_ms']) < 30:
                    turn = leg['turn_ms']
                if abs(duration - leg['walk_ms']) < 50:
                    duration = leg['walk_ms']
            self.turn(turn)
            # Long reversals vary with frame cadence. Correct the measured heading
            # before a walk would miss its line by more than a metre.
            if abs(turn) > 600 and distance > 5:
                _, facing = self.pose()
                correction = turn_ms(facing, target)
                if abs(correction) * distance > TURN:
                    self.turn(correction)
            self.hold('W', max(65, duration))
        if 'look' in leg:
            self.turn(turn_ms(yaw, bearing(pos[0], pos[2], leg['look'])))
            pos, yaw = self.pose()
        return pos, yaw

    def attack(self, leg, key, earliest):
        # Moving melee targets can be behind the filmed landmark by the next swing.
        # Turn using A/D, never select by GUID or send an attack to the server.
        if 'target' in leg:
            target = target_position(self.active()[0], leg['target'])
            if target is not None:
                pos, yaw = self.pose()
                angle = turn_ms(yaw, bearing(pos[0], pos[2], target))
                if abs(angle) > 400 and math.dist(pos, target) < 16:
                    self.turn(angle)
        # Sample and turn during recovery, not after it. WinDrive holds for 90 ms
        # and settles for 150 ms, leaving 460 ms of the 700 ms recast.
        time.sleep(max(0, earliest - time.monotonic()))
        self.hold(key, 90)
        return time.monotonic() + .46

    def interact(self, slot):
        # Nearby coins can take X. A used slot, not the keypress, confirms activation.
        for attempt in range(4):
            if self.active()[0]['run_save']['lives'][slot] != 1:
                raise RuntimeError('Expected an unused prop')
            stamp = time.monotonic()
            self.hold('X', 150)
            for _ in range(8):
                if self.active()[0]['run_save']['lives'][slot] == 4:
                    return stamp, attempt
                time.sleep(.1)
        raise RuntimeError('No activation recorded after four X presses')

    @contextlib.contextmanager
    def capture(self, output):
        # HWND, never desktop capture. First encoded frame establishes the take clock.
        source = (f'gfxcapture=hwnd={self.hwnd}:capture_cursor=0:max_framerate=30,'
                  'hwdownload,format=bgra,scale=960:-2,format=yuv420p')
        with (output / 'ffmpeg.log').open('w') as log, subprocess.Popen([
                'ffmpeg', '-hide_banner', '-nostats', '-loglevel', 'warning', '-stats_period', '0.1',
                '-progress', 'pipe:1', '-filter_complex', source, '-an', '-c:v', 'libx264',
                '-preset', 'veryfast', '-tune', 'zerolatency', '-crf', '18', '-r', '30', '-t', '1200',
                '-n', output / 'take.mp4'], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                stderr=log, text=True) as proc:
            self.recorder = proc
            try:
                for line in proc.stdout:
                    if line.startswith('out_time_us=') and line[12:].strip().isdigit():
                        start = time.monotonic() - int(line[12:]) / 1e6
                        break
                else:
                    raise RuntimeError('No frames; inspect ffmpeg.log')
                # Keep draining progress so a long take cannot block the encoder.
                drain = threading.Thread(target=proc.stdout.read, daemon=True)
                drain.start()
                yield start
            finally:
                if proc.poll() is None:
                    print('q', file=proc.stdin, flush=True)
                    proc.wait(timeout=20)
            if proc.returncode:
                raise RuntimeError('Recording failed; inspect ffmpeg.log')


def play(args):
    plan = load(args.plan)
    if os.name != 'nt':
        raise ValueError('Playback requires the Windows native client')
    client = Client(args)
    client.fight = plan['fight']
    client.weapon = plan['weapon']
    if type(client.fight) is not int:
        raise ValueError('Invalid fight')
    content = client.instance / 'content'
    scene = load(content / 'fights' / f'{client.fight}.json')
    if compile_route(dict(plan, steps=plan['legs']), content) != plan:
        raise ValueError('Content or plan changed; recompile against the staged content')
    active, job = client.active()
    coins = client.coins
    if active['run_save']['kills'] or job != plan['profile']:
        raise ValueError(f"Start a fresh fight as profile {plan['profile']}; found {job}")
    report = dict(video=plan['video'], fps=plan['fps'], fight=client.fight, profile=job,
                  sha256=plan['sha256'], source=plan['source'], complete=False, events=[])
    with client.controls():
        if math.dist(client.pose()[0], plan['legs'][0]['at']) > 3:
            raise ValueError('Stand at the entrance before recording')
        args.out.mkdir(parents=True, exist_ok=False)
        try:
            with client.minimap(plan['minimap_zoom']), client.capture(args.out) as start:
                report['minimap_zoom'] = plan['minimap_zoom']
                next_press = start
                for leg in plan['legs']:
                    pos, yaw = client.walk(leg)
                    wait = start + leg['t'] - time.monotonic()
                    if wait > 0:
                        time.sleep(wait)
                    client.guard()
                    current, profile = client.active()
                    if profile != job:
                        raise RuntimeError('Combat profile changed during the take')
                    row = dict(name=leg['name'], frame=leg['frame'], at=leg['at'], position=pos,
                               heading=yaw, check=leg.get('check', ''), issues=[])
                    stamp = time.monotonic()
                    if 'slot' in leg:
                        stamp, missed = client.interact(leg['slot'])
                        if missed:
                            row['issues'].append(f'{missed} X input(s) before confirmed activation')
                    if 'box' in leg:
                        counts, placed = inspect_pack(scene, active, leg['box'])
                        row.update(expected=leg['count'], initial=counts, placed=placed)
                        if counts != leg['count']:
                            row['issues'].append(f"Initial pack: {counts}, expected {leg['count']}")
                    row['take'] = round(stamp - start, 4)
                    report['events'].append(row)
                    time.sleep(leg.get('pause', 0) / 1000)
                    # The filmed exit cue is the defeat, not the attack that may cause it.
                    defeat = leg.get('clear') == 'exit'
                    already_open = defeat and current['run_save']['exit_open']
                    if already_open:
                        row['issues'].append('Exit already open before defeat cue; review preceding swings')
                    if leg['inputs'] and not already_open:
                        began = time.monotonic()
                        for ms, key in leg['inputs']:
                            next_press = client.attack(leg, key, max(next_press, began + ms / 1000))
                        time.sleep(max(0, began + leg['attack'] / 1000 - time.monotonic()))
                    if 'clear' in leg and not already_open:
                        # A missed swing can leave a solid spawner across the path.
                        # Confirm destruction after recovery before walking through.
                        limit = 24 if defeat else 4
                        for extra in range(limit + 1):
                            time.sleep(max(0, next_press - time.monotonic()))
                            save = client.active()[0]['run_save']
                            if (save['exit_open'] if defeat else save['lives'][leg['target']] == 2):
                                if defeat:
                                    row['take'] = round(time.monotonic() - start, 4)
                                if extra:
                                    row['issues'].append(f"{extra} extra strike(s) to clear {leg['track']}")
                                break
                            if extra == limit:
                                raise RuntimeError(f"{leg['name']}: failed to clear {leg['clear']}")
                            next_press = client.attack(leg, '1', next_press)
                    save = client.active()[0]['run_save']
                    row.update(kills=save['kills'], goals=save['goals'], exit=save['exit_open'],
                               coins=client.coins - coins)
                    print(f"{row['take']:7.2f}  {row['name']}", flush=True)
                time.sleep(2)
            report['complete'] = True
        except (OSError, ValueError, RuntimeError, KeyboardInterrupt) as error:
            report['stopped'] = str(error) or 'Interrupted'
            raise
        finally:
            (args.out / 'review.json').write_text(json.dumps(report, indent=2), encoding='utf-8')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--version', action='version', version='Studio replay 1')
    verbs = parser.add_subparsers(dest='command', required=True)
    build = verbs.add_parser('compile', help='resolve the route against fight content')
    build.add_argument('route', type=Path)
    build.add_argument('plan', type=Path)
    build.add_argument('--content', type=Path, default=ROOT / 'data/content')
    run = verbs.add_parser('run', help='walk the compiled route and record the client window')
    run.add_argument('plan', type=Path)
    run.add_argument('out', type=Path, help='new take directory')
    run.add_argument('--run', type=Path, required=True)
    run.add_argument('--instance', type=Path, required=True)
    run.add_argument('--pid', type=int, required=True)
    args = parser.parse_args()
    try:
        if args.command == 'compile':
            plan = compile_route(load(args.route), args.content)
            with args.plan.open('x', encoding='utf-8') as dest:
                json.dump(plan, dest, indent=2)
        else:
            play(args)
    except (OSError, KeyError, ValueError, TypeError, RuntimeError, subprocess.SubprocessError) as error:
        parser.exit(1, f'replay: {error}\n')


if __name__ == '__main__':
    main()
