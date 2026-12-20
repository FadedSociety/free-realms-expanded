"""Compare paired replay stills using local Ollama, FFmpeg and Pillow.

python -I studio/vision.py ORIGINAL.mp4 TAKE/review.json OUT --at "Opening pack" --at "Pool"

Omit --at for all recorded checkpoints. Load OUT/vision.json in Replay instead of
review.json. Inspect the numbered image pairs before acting on any suggestion.
These are cropped visible counts, never authoritative spawn or drop counts.
"""
import argparse
import base64
from collections import Counter
import http.client
import io
import json
from pathlib import Path
import subprocess

from PIL import Image, ImageDraw

MODEL = 'qwen3-vl:8b-instruct'
COLORS = {'enemy': '#ff6969', 'pickup': '#ffd342', 'spawner': '#68ef94', 'bones': '#84daff'}
PROMPT = (
    'Detect all living monsters (e.g. toads, frogs, crabs, crayfish and ghosts) on the ground as enemy. '
    'They can be small and very dark purple, black, spotted pink or green. Include monsters at a distance. '
    'Also locate any dropped loot or coins (pickup), monster tunnel logs or spawn structures (spawner) '
    'or interactable pile of skeletal bones (bones). One centre point per object, normalized x,y in 0..1000. '
    'Exclude the human avatar, corpses, labels, mushrooms, normal rocks, crystals, effects, and HUD. '
    'Report only what is actually visible; no guessing.'
)
COUNT_PROMPT = (
    'Count visible living monsters (toads, crayfish, ghosts, bosses), ground loot (coins, gold chests, '
    'pickups), monster spawning tunnels or logs, and skeletal bone piles in this video game still. '
    'Exclude the player, labels, chat, HUD, dots, rocks and scenery. Report 0 if not visible. '
    'Count each body once, do not estimate hidden objects.'
)
COUNTS = {'type': 'object', 'required': list(COLORS), 'properties': {
    k: {'type': 'integer', 'minimum': 0, 'maximum': 100} for k in COLORS}}
POINT = {'type': 'integer', 'minimum': 0, 'maximum': 1000}
SCHEMA = {'type': 'object', 'required': ['objects'], 'properties': {
    'objects': {'type': 'array', 'maxItems': 24, 'items': {'type': 'object', 'required': ['kind', 'label', 'x', 'y'],
        'properties': {'kind': {'type': 'string', 'enum': list(COLORS)},
                       'label': {'type': 'string', 'maxLength': 36}, 'x': POINT, 'y': POINT}}}}}


def still(video, seconds):
    data = subprocess.check_output(['ffmpeg', '-v', 'error', '-nostdin', '-ss', str(seconds), '-i', video,
                                    '-frames:v', '1', '-vf', 'scale=1100:-2', '-f', 'image2pipe',
                                    '-vcodec', 'png', '-'])
    with Image.open(io.BytesIO(data)) as frame:
        w, h = frame.size
        box = (int(w * .15), int(h * .10), int(w * .84), int(h * .75))
        # Remove the minimap and hotbar. Lift shadows only on the model input, not the take.
        return frame.crop(box).convert('RGB').point(lambda x: 255 * (x / 255) ** .59)


def infer(encoded, prompt, schema):
    body = {'model': MODEL, 'prompt': prompt, 'images': [encoded],
            'format': schema, 'options': {'temperature': 0, 'num_ctx': 4096, 'num_predict': 1600},
            'stream': False, 'keep_alive': '1m'}
    # No cloud provider, redirects, environment proxy or automatic model downloads.
    conn = http.client.HTTPConnection('127.0.0.1', 11434, timeout=90)
    try:
        conn.request('POST', '/api/generate', json.dumps(body), {'Content-Type': 'application/json'})
        response = conn.getresponse()
        data = json.load(response)
        if response.status != 200:
            raise OSError(data.get('error', f'Ollama returned {response.status}'))
        if not data.get('done') or data.get('done_reason') == 'length':
            raise ValueError('Incomplete local vision response')
        return json.loads(data['response'])
    finally:
        conn.close()


def detect(image):
    buf = io.BytesIO()
    image.save(buf, format='PNG')
    encoded = base64.b64encode(buf.getvalue()).decode()
    # Ask for totals in a separate context. A saturated point list is not a count.
    totals = infer(encoded, COUNT_PROMPT, COUNTS)
    if any(type(totals.get(k)) is not int or not 0 <= totals[k] <= 100 for k in COLORS):
        raise ValueError('Invalid frame totals')
    reading = {'counts': totals, 'objects': []}
    try:
        objects = infer(encoded, PROMPT, SCHEMA)['objects']
        if len(objects) >= 24:
            raise ValueError('Point limit reached')
        for obj in objects:
            if obj['kind'] not in COLORS or not all(0 <= obj[k] <= 1000 for k in ('x', 'y')):
                raise ValueError('Invalid detection')
        reading['objects'] = objects
        if Counter(obj['kind'] for obj in objects) != Counter(totals):
            reading['warning'] = 'Totals and circles disagree'
    except ValueError as error:
        reading['warning'] = f'Unresolved circles: {error}'
    return reading


def annotate(image, objects):
    draw = ImageDraw.Draw(image)
    for i, obj in enumerate(objects, 1):
        x, y = round(obj['x'] * (image.width - 1) / 1000), round(obj['y'] * (image.height - 1) / 1000)
        color = COLORS[obj['kind']]
        draw.ellipse((x - 9, y - 9, x + 9, y + 9), outline=color, width=2)
        draw.text((x + 9, y - 15), str(i), fill=color, stroke_width=2, stroke_fill='black')


def compare(event, original, take, fps, out):
    images = []
    result = {}
    for name, video, seconds in [('original', original, event['frame'] / fps), ('take', take, event['take'])]:
        image = still(video, seconds)
        # Separate requests: neither side sees the other counts or the authored roster.
        reading = detect(image)
        result[name] = dict(reading, seconds=seconds)
        annotate(image, reading['objects'])
        images.append(image)
    sheet = Image.new('RGB', (sum(im.width for im in images), max(im.height for im in images) + 42))
    draw = ImageDraw.Draw(sheet)
    x = 0
    for image, (side, reading) in zip(images, result.items()):
        sheet.paste(image, (x, 42))
        status = reading.get('warning', 'Verify circles manually')
        draw.text((x + 6, 2), f"{side} {reading['seconds']:.3f} s | candidates only | {status}")
        for i, (kind, color) in enumerate(COLORS.items()):
            draw.text((x + 6 + 115 * i, 20), f"{kind}: {reading['counts'].get(kind, 0)}", fill=color)
        x += image.width
    sheet.save(out)
    result['image'] = out.name
    return result


def summary(pair):
    a, b = (pair[side]['counts'] for side in ('original', 'take'))
    counts = ', '.join(f'{k} {a.get(k, 0)}/{b.get(k, 0)}' for k in COLORS)
    warnings = ''.join(f" {s}: {pair[s]['warning']}." for s in ('original', 'take') if 'warning' in pair[s])
    return f'Qwen visible only (original/take): {counts}.{warnings} Inspect {pair["image"]}.'


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('original', type=Path)
    parser.add_argument('report', type=Path)
    parser.add_argument('out', type=Path, help='new evidence directory')
    parser.add_argument('--at', action='append', help='checkpoint name (repeatable)')
    args = parser.parse_args()
    try:
        report = json.loads(args.report.read_bytes())
        take = args.report.with_name('take.mp4')
        if not args.original.is_file() or not take.is_file() or take.samefile(args.original):
            raise ValueError('Provide separate original and take.mp4 recordings')
        missing = set(args.at or []) - {event['name'] for event in report['events']}
        if missing or not report['events']:
            raise ValueError(f'No recorded checkpoints for {sorted(missing)}')
        args.out.mkdir(parents=True, exist_ok=False)
        report['vision_model'] = MODEL
        for i, event in enumerate(report['events']):
            if args.at and event['name'] not in args.at:
                continue
            try:
                pair = compare(event, args.original, take, report['fps'], args.out / f'{i:03}.png')
            except ValueError as error:
                message = f'Qwen unresolved: {error}. Review both frames manually.'
                event['issues'].append(message)
            else:
                event['vision'] = pair
                message = summary(pair)
                if pair['original']['counts'] != pair['take']['counts'] or any(
                        'warning' in pair[s] for s in ('original', 'take')):
                    event['issues'].append(message)
            print(event['name'], message, flush=True)
            (args.out / 'vision.json').write_text(json.dumps(report, indent=2), encoding='utf-8')
    except (OSError, ValueError, KeyError, TypeError, http.client.HTTPException, subprocess.CalledProcessError) as error:
        parser.exit(1, f'vision: {error}\n')


if __name__ == '__main__':
    main()
