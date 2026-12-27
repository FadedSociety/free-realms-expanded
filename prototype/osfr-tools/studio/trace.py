"""Estimate a player path and visible red minimap markers locally (NumPy, Pillow, FFmpeg).

python -I studio/trace.py VIDEO.mp4 MAP.json TRACE.json [--path TRACK.json | --mosaic ZONE.json]

MAP.json example, in original video pixels (exclude the minimap rim):
  {"fight":14007,"center":[1174,114],"radius":92,"pixels_per_meter":2.82,
   "rotation":-90,"z_axis":"down","anchors":[[0,234,205]],"step":6}

Use a fixed, player-centred map. At rotation 0, +X is right and +Z points
"down" (default) or "up". Rotation is clockwise in degrees; -90 puts +X up.
Use [frame,x,z] anchors at known positions and after cuts to reset drift.
Step defaults to about 5 samples/s. Alternatively --path takes measured
[frame,x,z,confidence] rows instead of anchors and step. Frames start at 0.
With --mosaic, use the north-up zone JSON and its sibling PNG instead of
anchors. Set rotation to -90, z_axis to down and keep zoom fixed. Optionally
set "bounds":[xmin,zmin,xmax,zmax] in MAP.json to search a smaller room or
dungeon. Include the surrounding terrain visible on the minimap. Each frame
is matched independently, so tracking can resume after a cut.
Confidence is supplied or the map correlation peak (0 if lost or ambiguous).
Dots can overlap or move; these are estimates, not a spawn list or content edits.
"""
import argparse
from fractions import Fraction
import json
import math
from pathlib import Path
import subprocess

import numpy as np
from PIL import Image, ImageFilter


def number(value):
    return type(value) in (int, float) and math.isfinite(value)


def positions(rows, measured):
    points = {}
    previous = -1
    for row in rows:
        if (not isinstance(row, list) or len(row) != (4 if measured else 3)
                or type(row[0]) is not int or row[0] <= previous or not all(map(number, row[1:]))
                or measured and not 0 <= row[3] <= 1):
            raise ValueError('Expected increasing nonnegative integer frames, finite x,z and path confidence in 0..1')
        previous = row[0]
        points[previous] = row[1:]
    if not points:
        raise ValueError('Supply at least one anchor or measured path point')
    return points


def crops(video, center, radius, first, last, stride):
    # Select before converting to RGB. Use decoded frame numbers, not rounded seek times.
    size = 2 * radius
    x, y = center
    filters = (f'select=gte(n\\,{first})*not(mod(n-{first}\\,{stride})),'
               f'crop={size}:{size}:{x-radius}:{y-radius}:exact=1')
    command = ['ffmpeg', '-v', 'error', '-nostdin', '-xerror', '-protocol_whitelist', 'file',
               '-i', video, '-map', '0:v:0', '-vf', filters, '-fps_mode', 'passthrough']
    if last is not None:
        command += ['-frames:v', str((last - first) // stride + 1)]
    command += ['-pix_fmt', 'rgb24', '-f', 'rawvideo', '-']
    with subprocess.Popen(command, stdout=subprocess.PIPE) as proc:
        frame = first
        while data := proc.stdout.read(size * size * 3):
            yield frame, np.frombuffer(data, np.uint8).reshape(size, size, 3)
            frame += stride
        if proc.wait() or last is not None and frame <= last:
            raise ValueError(f'Could not decode video through frame {frame}')


def red_dots(image, distance, radius):
    # Separate nearby diamonds by peak rather than counting connected red blobs.
    r, g, b = image.transpose(2, 0, 1)
    excess = np.maximum(0, r.astype(np.int16) - np.maximum(g, b))
    smooth = Image.fromarray(excess.astype(np.uint8)).filter(ImageFilter.GaussianBlur(radius / 68))
    score = np.asarray(smooth, dtype=np.int16)
    contrast = score - np.asarray(smooth.filter(ImageFilter.GaussianBlur(radius / 18)))
    # Contrast alone favours the outer edges of two touching diamonds and leaves
    # room for a third detection in the saddle. Only accept local intensity peaks.
    peaks = np.asarray(smooth.filter(ImageFilter.MaxFilter(5)))
    y, x = np.where((score == peaks) & (score > 100) & (contrast > 45)
                    & (distance <= radius) & (distance > .055 * radius))
    dots = []
    for i in np.argsort(score[y, x])[::-1]:
        u, v = int(x[i]) - radius, int(y[i]) - radius
        if all((u-a)**2 + (v-b)**2 > (.06 * radius)**2 for a, b in dots):
            dots.append((u, v))
    return dots


def movement(previous, current, radius):
    # The player moves opposite to the map. Phase correlation gives a wrapped
    # translation; fit a parabola about the peak to reduce accumulated rounding.
    cross = previous * current.conj()
    correlation = np.fft.irfft2(cross / np.maximum(abs(cross), 1))
    y, x = np.unravel_index(correlation.argmax(), correlation.shape)
    y, x = (int(y) + radius) % (2 * radius) - radius, (int(x) + radius) % (2 * radius) - radius
    peak = float(correlation[y, x])
    if peak < .08 or math.hypot(x, y) > radius / 2:
        return 0, 0, 0

    def refine(a, b):
        return (float(b) - float(a)) / (2 * (2 * peak - float(a) - float(b)) + 1e-8)

    return (x + refine(correlation[y, x-1], correlation[y, x+1]),
            y + refine(correlation[y-1, x], correlation[y+1, x]), min(peak, 1))


def mosaic_matcher(path, config):
    """Precompute the terrain energy under a circular HUD window at every map pixel."""
    meta = json.loads(path.read_bytes())
    unit = meta['units_per_px']
    ox, oz = meta['origin_world']['x'], meta['origin_world']['z']
    if (config['rotation'] != -90 or config['z_axis'] != 'down'
            or meta['axes']['row'] != '-x' or meta['axes']['col'] != '+z'
            or not all(map(number, (unit, ox, oz))) or unit <= 0):
        raise ValueError('Mosaic requires north-up coordinates (+X up, +Z right) and positive units_per_px')
    with Image.open(path.with_name(meta['image'])) as source:
        if source.size != (meta['width_px'], meta['height_px']):
            raise ValueError('Mosaic dimensions differ from its metadata')
        box = (0, 0, *source.size)
        if 'bounds' in config:
            xmin, zmin, xmax, zmax = config['bounds']
            if not all(map(number, config['bounds'])) or xmin >= xmax or zmin >= zmax:
                raise ValueError('Expected bounds [xmin,zmin,xmax,zmax]')
            box = (max(0, math.floor((zmin-oz)/unit)), max(0, math.floor((ox-xmax)/unit)),
                   min(source.width, math.ceil((zmax-oz)/unit)), min(source.height, math.ceil((ox-xmin)/unit)))
        left, top, right, bottom = box
        ox, oz = ox - top*unit, oz + left*unit
        span_x, span_z = (bottom-top)*unit, (right-left)*unit
        ppm = config['pixels_per_meter']
        h, w = round(span_x*ppm), round(span_z*ppm)
        radius = config['radius']
        # Pad for linear convolution. Preserve a centre even along the edge of the map.
        shape = tuple((size + 2*radius + 31) // 32 * 32 for size in (h, w))
        if min(h, w) < 1 or math.prod(shape) > 4_000_000:
            raise ValueError('Empty or oversized mosaic search; set tighter world bounds')
        terrain = np.asarray(source.crop(box).getchannel('G').resize((w, h), Image.Resampling.BILINEAR), dtype='f')

    def spectrum(a):
        return np.fft.rfft2(a, s=shape, axes=(0, 1))

    def correlate(a, b):
        plane = np.fft.irfft2(a*b, s=shape, axes=(0, 1))
        offset = radius - 1
        return plane[offset:offset+h, offset:offset+w]

    y, x = np.ogrid[-radius:radius, -radius:radius]
    distance = np.hypot(y, x)
    mask = (distance < radius) & (distance > .08*radius)
    count = mask.sum()
    base = spectrum(terrain)
    squares = spectrum(terrain*terrain)

    def terrain_norm(visible, n):
        window = spectrum(visible[::-1, ::-1].astype('f'))
        total = correlate(base, window)
        variance = correlate(squares, window) - total*total/n
        return np.sqrt(np.maximum(variance, n*4))

    norm = terrain_norm(mask, count)

    def locate(image):
        green = image[:, :, 1].astype('f')
        # Dense red diamonds and bright HUD icons cover the terrain. Exclude
        # them from BOTH images, not just the numerator of the correlation.
        visible = mask & (image[:, :, 0] < green + 30) & (green < 120)
        n = visible.sum()
        # Keep the circular fast path for sparse overlays and brightly painted
        # maps where these colours would remove too much of the room.
        if not .65*count <= n < .97*count:
            visible, n = mask, count
        green -= green.mean(where=visible)
        green *= visible
        energy = (green*green).sum()
        if energy < n*4:
            return 0, 0, 0
        scores = correlate(base, spectrum(green[::-1, ::-1]))
        scores /= norm if visible is mask else terrain_norm(visible, n)
        scores /= math.sqrt(energy)
        row, col = np.unravel_index(scores.argmax(), scores.shape)
        peak = float(scores[row, col])
        # Reject featureless views and near-ties in distant, repeated rooms.
        gap = max(2, radius // 5)
        scores[max(0, row-gap):row+gap+1, max(0, col-gap):col+gap+1] = -1
        if peak < .65 or peak - scores.max() < .04:
            return 0, 0, 0
        return ox - (row+.5)*span_x/h, oz + (col+.5)*span_z/w, min(1, peak)

    return locate


def samples(frames, config, points, measured, start, locate=None):
    radius = config['radius']
    angle = math.radians(config['rotation'])
    c, s = math.cos(angle) / config['pixels_per_meter'], math.sin(angle) / config['pixels_per_meter']
    sign = 1 if config['z_axis'] == 'down' else -1

    def project(u, v):
        return c*u + s*v, sign * (c*v - s*u)

    y, x = np.ogrid[-radius:radius, -radius:radius]
    distance = np.hypot(x, y)
    if not measured and locate is None:
        origin = min(points)
        # Taper the stationary arrow and rim. Green preserves terrain, not the red markers.
        window = np.clip(np.minimum(radius - distance, distance - .08 * radius) / (.12 * radius), 0, 1).astype('f')
    for frame, image in frames:
        if locate is not None:
            px, pz, confidence = locate(image)
        elif measured:
            if frame not in points:
                continue
            px, pz, confidence = points[frame]
        else:
            if frame not in points and (frame - origin) % config['step']:
                continue
            if frame in points:
                px, pz = points[frame]
                confidence = 1
            # After a cut there is no valid origin for relative shifts until the next anchor.
            if confidence:
                green = image[:, :, 1].astype('f')
                current = np.fft.rfft2((green - green.mean()) * window)
                if frame not in points:
                    du, dv, confidence = movement(previous, current, radius)
                    dx, dz = project(du, dv)
                    px += dx
                    pz += dz
                previous = current
        if frame < start:
            continue
        dots = []
        if measured or confidence:
            for u, v in red_dots(image, distance, radius):
                dx, dz = project(u, v)
                dots.append([round(px + dx, 2), round(pz + dz, 2)])
        x, z, quality = points[frame] if measured else (round(px, 3), round(pz, 3), round(confidence, 4))
        yield dict(frame=frame, x=x, z=z, confidence=quality, dots=dots)


def extract(video, calibration, path=None, start=0, end=None, mosaic=None):
    if not video.is_file():
        raise ValueError('Provide a local video file')
    info = json.loads(subprocess.check_output([
        'ffprobe', '-v', 'error', '-protocol_whitelist', 'file', '-select_streams', 'v:0', '-show_entries',
        'stream=width,height,avg_frame_rate', '-of', 'json', video]))['streams']
    if not info:
        raise ValueError('No video stream')
    fps = float(Fraction(info[0]['avg_frame_rate']))
    config = json.loads(calibration.read_bytes())
    fight, center, radius = config['fight'], config['center'], config['radius']
    if type(fight) is not int or fight <= 0 or fps <= 0 or start < 0 or end is not None and end < start:
        raise ValueError('Expected a positive fight ID, video fps and a valid frame range')
    if (type(radius) is not int or radius < 2 or not isinstance(center, list) or len(center) != 2
            or any(type(p) is not int or not radius <= p <= size - radius
                   for p, size in zip(center, (info[0]['width'], info[0]['height'])))):
        raise ValueError('Integer minimap center and radius must fit inside the video')
    if (not number(config['pixels_per_meter']) or config['pixels_per_meter'] <= 0
            or not number(config.setdefault('rotation', 0)) or config.setdefault('z_axis', 'down') not in ('up', 'down')):
        raise ValueError('Expected positive pixels_per_meter, rotation in degrees and z_axis up or down')
    measured = path is not None
    locate = None
    if measured:
        points = positions(json.loads(path.read_bytes()), True)
        config.pop('anchors', None)
        config.pop('step', None)
        config['path'] = path.name
        selected = [n for n in points if n >= start and (end is None or n <= end)]
        if not selected:
            raise ValueError('No path points in frame range')
        first, end = selected[0], selected[-1]
        stride = math.gcd(*(n - first for n in selected)) or 1
    else:
        step = config.setdefault('step', max(1, round(fps / 5)))
        if type(step) is not int or step < 1:
            raise ValueError('step must be a positive integer frame count')
        if mosaic is not None:
            config.pop('anchors', None)
            config['mosaic'] = mosaic.name
            locate = mosaic_matcher(mosaic, config)
            points, first, stride = {}, start, step
        else:
            points = positions(config['anchors'], False)
            first = max((n for n in points if n <= start), default=min(points))
            if end is not None and first > end:
                raise ValueError('No anchor before end frame')
            stride = math.gcd(step, *(n - first for n in points))
    frames = crops(video, center, radius, first, end, stride)
    result = list(samples(frames, config, points, measured, start, locate))
    if not result or not measured and points and max(points) > result[-1]['frame'] and end is None:
        raise ValueError('No samples in range or anchor beyond video')
    return dict(fight=fight, video=video.stem, fps=fps, estimated=True, calibration=config, samples=result)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('video', type=Path)
    parser.add_argument('calibration', type=Path)
    parser.add_argument('out', type=Path, help='new trace JSON file (never overwrites)')
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--path', type=Path, help='import measured frame,x,z,confidence rows')
    mode.add_argument('--mosaic', type=Path, help='locate each frame on a georeferenced zone mosaic')
    parser.add_argument('--start', type=int, default=0, help='first frame to include')
    parser.add_argument('--end', type=int, help='last frame to include')
    parser.add_argument('--version', action='version', version='%(prog)s 1')
    args = parser.parse_args()
    try:
        if args.out.exists():
            raise ValueError(f'Choose a new output file: {args.out} already exists')
        result = extract(args.video, args.calibration, args.path, args.start, args.end, args.mosaic)
        with args.out.open('x', encoding='utf-8') as out:
            json.dump(result, out, allow_nan=False, separators=(',', ':'))
    except (OSError, ValueError, KeyError, TypeError, OverflowError, ZeroDivisionError, subprocess.CalledProcessError) as error:
        parser.exit(1, f'trace: {error}\n')
    except KeyboardInterrupt:
        parser.exit(130, 'trace: interrupted\n')


if __name__ == '__main__':
    main()
