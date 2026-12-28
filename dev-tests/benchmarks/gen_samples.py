#!/usr/bin/env python3
"""Generate version histories of creative files for the Takewhale storage benchmark.

Every sample is synthetic and seeded, so a rerun makes byte-identical files.
Usage: gen_samples.py OUT_DIR [dataset ...]
Datasets: psd tiff jpg exr prores h264 wav glb obj
Each dataset writes OUT_DIR/<dataset>/vNN/<files> plus OUT_DIR/<dataset>/edits.txt.
"""
import io, json, os, struct, subprocess, sys, wave, zlib
import numpy as np
from PIL import Image

OUT = sys.argv[1]


def rng(seed):
    return np.random.default_rng(seed)


def photo_like(h, w, seed, grain=3.0):
    """Natural-looking image: multi-octave smooth noise, gradients and film grain (uint8 RGB)."""
    r = rng(seed)
    img = np.zeros((h, w, 3), np.float32)
    for octave, amp in ((8, 90), (32, 45), (128, 22), (512, 10)):
        small = r.random((max(2, h * octave // w + 1), octave + 1, 3)).astype(np.float32)
        big = np.array(Image.fromarray((small * 255).astype(np.uint8)).resize((w, h), Image.BICUBIC), np.float32) / 255
        img += (big - 0.5) * amp
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    img += (yy / h * 60)[..., None] + np.array([110, 100, 90], np.float32)
    img += xx[..., None] / w * np.array([10, -5, 15], np.float32)
    img += r.normal(0, grain, img.shape).astype(np.float32)
    return np.clip(img, 0, 255).astype(np.uint8)


def paint(img, seed, x, y, w, h, strength=60):
    """A local brush/heal edit: blend a soft patch of new texture into a region (in place)."""
    patch = photo_like(h, w, seed).astype(np.float32)
    yy, xx = np.mgrid[0:h, 0:w]
    mask = np.clip(1 - (((xx - w / 2) / (w / 2)) ** 2 + ((yy - h / 2) / (h / 2)) ** 2), 0, 1)[..., None] * strength / 100
    region = img[y:y + h, x:x + w, :3].astype(np.float32)
    img[y:y + h, x:x + w, :3] = np.clip(region * (1 - mask) + patch * mask, 0, 255).astype(img.dtype)


def vdir(ds, n):
    d = os.path.join(OUT, ds, f"v{n:02d}")
    os.makedirs(d, exist_ok=True)
    return d


def log_edits(ds, edits):
    with open(os.path.join(OUT, ds, "edits.txt"), "w") as f:
        for i, e in enumerate(edits, 1):
            f.write(f"v{i:02d}: {e}\n")


# ---------------------------------------------------------------- PSD
def gen_psd():
    from psd_tools import PSDImage
    from psd_tools.api.layers import PixelLayer
    W, H = 3000, 2000
    bg = photo_like(H, W, 1)
    tex = np.dstack([photo_like(H, W, 2, grain=8), np.full((H, W), 128, np.uint8)])
    retouch = np.zeros((H, W, 4), np.uint8)
    gfx = np.zeros((H, W, 4), np.uint8)
    gfx[1500:1800, 200:1400] = (240, 200, 40, 255)  # title bar
    gfx[1560:1740, 260:1340, :3] = 30
    extra = None
    hidden = set()
    gfx_off = (0, 0)
    edits = []

    def save(n, note):
        edits.append(note)
        psd = PSDImage.new("RGB", (W, H), depth=8)
        layers = [("Background", Image.fromarray(bg, "RGB")),
                  ("Texture overlay", Image.fromarray(tex, "RGBA")),
                  ("Retouch", Image.fromarray(retouch, "RGBA")),
                  ("Title graphics", Image.fromarray(gfx, "RGBA"))]
        if extra is not None:
            layers.append(("Shadow pass", Image.fromarray(extra, "RGBA")))
        for name, im in layers:
            top, left = gfx_off if name == "Title graphics" else (0, 0)
            lay = PixelLayer.frompil(im, psd, name, top, left)
            lay.visible = name not in hidden
            psd.append(lay)
        comp = np.array(psd.composite().convert("RGB"))  # what Photoshop stores as the flattened preview
        psd._record.image_data.set_data([comp[..., c].tobytes() for c in range(3)], psd._record.header)
        psd.save(os.path.join(vdir("psd", n), "poster.psd"))

    save(1, "first save: 3000x2000 RGB, 4 pixel layers")
    paint(retouch, 101, 800, 400, 300, 300, 100); retouch[400:700, 800:1100, 3] = np.maximum(retouch[400:700, 800:1100, 3], 200)
    save(2, "retouch: brush patch on the Retouch layer (300x300 px)")
    paint(bg, 102, 2000, 900, 250, 250)
    save(3, "heal: spot fix on the Background layer (250x250 px)")
    extra = np.zeros((H, W, 4), np.uint8); extra[1450:1850, 150:1500] = (0, 0, 0, 90)
    save(4, "new layer: Shadow pass added")
    gfx_off = (-40, 60)
    save(5, "move: Title graphics layer moved 60 px right, 40 px up")
    paint(retouch, 105, 1500, 300, 400, 200, 100); retouch[300:500, 1500:1900, 3] = 220
    save(6, "retouch: second brush patch (400x200 px)")
    tex[..., :3] = np.clip(tex[..., :3].astype(np.int16) + 18, 0, 255).astype(np.uint8)
    save(7, "adjust: brightness +18 baked into the whole Texture overlay layer (global layer change)")
    hidden.add("Texture overlay")
    save(8, "hide: Texture overlay hidden")
    gfx[1560:1740, 260:1340, :3] = (200, 20, 20)
    save(9, "recolour: title box fill changed")
    paint(bg, 109, 300, 200, 500, 400)
    save(10, "heal: larger fix on the Background layer (500x400 px)")
    hidden.discard("Texture overlay")
    save(11, "show: Texture overlay visible again")
    paint(bg, 111, 1200, 1100, 200, 200); paint(bg, 112, 2500, 300, 150, 150)
    save(12, "heal: two small spot fixes on the Background")
    extra = None
    save(13, "delete: Shadow pass layer removed")
    paint(retouch, 114, 100, 100, 600, 600, 100); retouch[100:700, 100:700, 3] = 180
    save(14, "retouch: large brush patch (600x600 px)")
    gfx_off = (0, 0); gfx[1500:1800, 200:1400, :3] = (40, 160, 240); gfx[1560:1740, 260:1340, :3] = 255
    save(15, "final: title graphics moved back and recoloured")
    log_edits("psd", edits)


# ---------------------------------------------------------------- photo (16-bit TIFF master + JPEG exports)
def gen_photo():
    W, H = 4000, 3000
    img = (photo_like(H, W, 21, grain=4).astype(np.uint16) * 257)
    rr = rng(22)
    img = np.clip(img.astype(np.int32) + rr.integers(-200, 200, img.shape), 0, 65535).astype(np.uint16)
    edits = []

    def save(n, note):
        edits.append(note)
        tif = os.path.join(vdir("tiff", n), "photo.tif")
        write_tiff16(tif, img)
        jd = vdir("jpg", n)
        Image.fromarray((img >> 8).astype(np.uint8), "RGB").save(os.path.join(jd, "photo.jpg"), quality=92)

    def spot(seed, x, y, s):
        sub = (img[y:y + s, x:x + s] >> 8).astype(np.uint8).copy()
        paint(sub, seed, 0, 0, s, s)
        img[y:y + s, x:x + s] = sub.astype(np.uint16) * 257

    save(1, "first export from the raw developer: 4000x3000, 16-bit RGB")
    for i, (x, y, s) in enumerate([(500, 400, 80), (2100, 900, 60), (3300, 2400, 90), (1200, 2000, 70)]):
        spot(30 + i, x, y, s)
        save(2 + i, f"dust spot removed at ({x},{y}), {s} px")
    region = img[800:2200, 1000:3000].astype(np.int32)
    img[800:2200, 1000:3000] = np.clip(region * 1.08, 0, 65535).astype(np.uint16)
    save(6, "dodge: brightened a 2000x1400 px region")
    spot(40, 2500, 1500, 300)
    save(7, "retouch: object removed (300x300 px)")
    img[:] = np.clip(img.astype(np.float32) ** 1.02 / 65535 ** 0.02, 0, 65535).astype(np.uint16)
    save(8, "global tone curve (every pixel changes)")
    spot(41, 100, 100, 120)
    save(9, "retouch: corner fix (120x120 px)")
    spot(42, 3700, 200, 100)
    save(10, "retouch: final spot fix (100x100 px)")
    log_edits("tiff", edits)
    log_edits("jpg", [e + " (re-exported as JPEG q92)" for e in edits])


def write_tiff16(path, a):
    """Uncompressed baseline 16-bit RGB TIFF, one strip per 16 rows (like most editors)."""
    H, W, _ = a.shape
    rows = 16
    data = a.astype(">u2").tobytes()
    strip = W * 3 * 2 * rows
    nstrips = (H + rows - 1) // rows
    offs_start = 8
    entries = []
    ifd_off = offs_start + len(data)
    # strip offsets/counts arrays after IFD
    n_tags = 11
    ifd_size = 2 + n_tags * 12 + 4
    bps_off = ifd_off + ifd_size
    so_off = bps_off + 6
    sc_off = so_off + 4 * nstrips
    offsets = [offs_start + i * strip for i in range(nstrips)]
    counts = [min(strip, len(data) - i * strip) for i in range(nstrips)]
    tags = [(256, 4, 1, W), (257, 4, 1, H), (258, 3, 3, bps_off), (259, 3, 1, 1), (262, 3, 1, 2),
            (273, 4, nstrips, so_off), (277, 3, 1, 3), (278, 4, 1, rows), (279, 4, nstrips, sc_off),
            (284, 3, 1, 1), (339, 3, 3, bps_off + 0)]
    tags[-1] = (339, 3, 1, 1)
    with open(path, "wb") as f:
        f.write(b"MM\x00\x2a" + struct.pack(">I", ifd_off))
        f.write(data)
        f.write(struct.pack(">H", len(tags)))
        for tag, typ, cnt, val in tags:
            if typ == 3 and cnt == 1:
                f.write(struct.pack(">HHIHH", tag, typ, cnt, val, 0))
            else:
                f.write(struct.pack(">HHII", tag, typ, cnt, val))
        f.write(struct.pack(">I", 0))
        f.write(struct.pack(">HHH", 16, 16, 16))
        f.write(struct.pack(f">{nstrips}I", *offsets))
        f.write(struct.pack(f">{nstrips}I", *counts))


# ---------------------------------------------------------------- EXR sequence
def gen_exr():
    W, H, N = 1920, 1080, 24
    plate = photo_like(H + 200, W + 400, 51).astype(np.float32) / 255
    edits = []

    def frame(i, grade=1.0, box=None, relight=None, extra_shift=0):
        x = i * 8 + extra_shift
        f = plate[100:100 + H, x:x + W] ** 2.2 * grade
        if relight and relight[0] <= i <= relight[1]:
            f = f * 1.15
        if box:
            bx, by, bw, bh, val = box
            ox = bx + i * 4
            f[by:by + bh, ox:ox + bw] = f[by:by + bh, ox:ox + bw] * 0.3 + np.array(val, np.float32)
        return f

    def write(n, note, frames):
        edits.append(note)
        d = vdir("exr", n)
        p = subprocess.Popen(["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "gbrpf32le",
                              "-s", f"{W}x{H}", "-i", "-", "-c:v", "exr", "-compression", "zip16",
                              "-format", "half", "-start_number", "1001", os.path.join(d, "shot010_comp.%04d.exr")],
                             stdin=subprocess.PIPE)
        for f in frames:
            # ffmpeg gbrp plane order is G, B, R
            p.stdin.write(np.ascontiguousarray(f[..., [1, 2, 0]].transpose(2, 0, 1)).astype("<f4").tobytes())
        p.stdin.close(); p.wait()

    state = dict(grade=1.0, box=None, relight=None)
    write(1, "first comp render: 24 frames, 1920x1080 half-float, ZIP16", [frame(i) for i in range(N)])
    state["box"] = (300, 500, 220, 160, (0.4, 0.1, 0.05))
    write(2, "comp fix: an element (220x160 px) changed in every frame", [frame(i, box=state["box"]) for i in range(N)])
    state["relight"] = (8, 13)
    write(3, "re-render frames 1009-1014 only (relight)", [frame(i, box=state["box"], relight=state["relight"]) for i in range(N)])
    write(4, "extend: 6 frames added at the end", [frame(i, box=state["box"], relight=state["relight"]) for i in range(N + 6)])
    state["box"] = (300, 500, 220, 160, (0.05, 0.3, 0.4))
    write(5, "comp fix: the element recoloured in every frame", [frame(i, box=state["box"], relight=state["relight"]) for i in range(N + 6)])
    write(6, "global grade: exposure +5% on every pixel of every frame",
          [frame(i, 1.05, state["box"], state["relight"]) for i in range(N + 6)])
    write(7, "re-render frames 1001-1004 only (relight)",
          [frame(i, 1.05, state["box"], (0, 3) if i < 4 else state["relight"]) for i in range(N + 6)])
    write(8, "comp fix: element moved down 40 px in every frame",
          [frame(i, 1.05, (300, 540, 220, 160, (0.05, 0.3, 0.4)), (0, 3) if i < 4 else state["relight"]) for i in range(N + 6)])
    log_edits("exr", edits)


# ---------------------------------------------------------------- video (ProRes master + H.264 delivery)
def gen_video():
    W, H, FPS = 1920, 1080, 24
    plates = [photo_like(H + 120, W + 1200, 60 + k) for k in range(6)]

    def shot(k, n, start=0, title=None, grade=1.0):
        out = []
        for i in range(start, start + n):
            f = plates[k][60:60 + H, i * 4:i * 4 + W].copy()
            if title:
                f[880:1000, 160:1100] = title
            if grade != 1.0:
                f = np.clip(f.astype(np.float32) * grade, 0, 255).astype(np.uint8)
            out.append(f)
        return out

    # timeline = list of (shot, frames, start, title, grade)
    tl = [[0, 72, 0, None, 1.0], [1, 72, 0, None, 1.0], [2, 48, 0, None, 1.0], [3, 48, 0, None, 1.0]]
    edits = []

    def export(n, note):
        edits.append(note)
        frames = [f for s in tl for f in shot(*s)]
        for ds, args, name in (("prores", ["-c:v", "prores_ks", "-profile:v", "3", "-pix_fmt", "yuv422p10le"], "cut.mov"),
                               ("h264", ["-c:v", "libx264", "-crf", "18", "-preset", "medium", "-pix_fmt", "yuv420p", "-threads", "1"], "cut.mp4")):
            p = subprocess.Popen(["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24",
                                  "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", *args,
                                  "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact",
                                  os.path.join(vdir(ds, n), name)], stdin=subprocess.PIPE)
            for f in frames:
                p.stdin.write(f.tobytes())
            p.stdin.close(); p.wait()

    export(1, "first cut: 4 shots, 10 s, 1080p24")
    tl[3][1] = 24
    export(2, "trim: last shot shortened by 1 s")
    tl.insert(2, [4, 24, 0, None, 1.0])
    export(3, "insert: a new 1 s shot in the middle")
    tl[1][3] = (240, 240, 240)
    export(4, "title: lower-third title added over shot 2 (3 s)")
    tl[0][2] = 24
    export(5, "slip: shot 1 starts 1 s later in its source")
    tl[1][3] = (250, 200, 40)
    export(6, "title: lower-third recoloured")
    for s in tl:
        s[4] = 1.06
    export(7, "colour grade: every frame brightened 6%")
    tl.append([5, 48, 0, None, 1.06])
    export(8, "extend: a 2 s end shot added")
    log_edits("prores", [e + " (ProRes 422 HQ export)" for e in edits])
    log_edits("h264", [e + " (H.264 CRF 18 export)" for e in edits])


# ---------------------------------------------------------------- audio
def gen_wav():
    SR = 48000
    r = rng(70)
    t = np.arange(SR * 180) / SR
    music = (0.3 * np.sin(2 * np.pi * 110 * t) * (1 + 0.5 * np.sin(2 * np.pi * 0.25 * t))
             + 0.2 * np.sin(2 * np.pi * 220.5 * t + np.sin(2 * np.pi * 3 * t))
             + 0.05 * r.normal(0, 1, t.size))
    mix = np.stack([music, np.roll(music, 300)], 1)
    edits = []

    def save(n, note, a):
        edits.append(note)
        pcm = np.clip(a * 8388607 * 0.7, -8388608, 8388607).astype(np.int32)
        b = pcm.astype("<i4").view(np.uint8).reshape(-1, 4)[:, :3].tobytes()
        with wave.open(os.path.join(vdir("wav", n), "mix.wav"), "wb") as w:
            w.setnchannels(2); w.setsampwidth(3); w.setframerate(SR); w.writeframes(b)

    a = mix.copy(); save(1, "first mix: 3 min stereo, 48 kHz 24-bit", a)
    a = a[:SR * 170]; save(2, "trim: last 10 s cut", a)
    a[SR * 30:SR * 40] *= 0.7; save(3, "volume: 10 s section turned down", a)
    ins = 0.2 * np.sin(2 * np.pi * 330 * np.arange(SR * 5) / SR)
    a = np.concatenate([a[:SR * 60], np.stack([ins, ins], 1), a[SR * 60:]]); save(4, "insert: 5 s fill added at 1:00", a)
    a[SR * 100:SR * 104] += 0.1 * r.normal(0, 1, (SR * 4, 2)); save(5, "punch-in: 4 s re-recorded", a)
    a = a * 0.9; save(6, "master gain -0.9 dB (every sample changes)", a)
    log_edits("wav", edits)


# ---------------------------------------------------------------- 3D (GLB + OBJ)
def gen_3d():
    r = rng(80)
    G = 400  # terrain grid
    ys, xs = np.mgrid[0:G, 0:G].astype(np.float32)
    height = (np.array(Image.fromarray(photo_like(G, G, 81)[..., 0]), np.float32) / 255) * 20
    rocks = [r.normal(0, 1, (20000, 3)).astype(np.float32) * [3, 2, 3] + [r.uniform(50, 350), 10, r.uniform(50, 350)] for _ in range(4)]
    tex = photo_like(2048, 2048, 82)
    tex2 = photo_like(1024, 1024, 83)
    node_pos = [[0, 0, 0] for _ in range(5)]
    state = dict(height=height, rocks=rocks, tex=tex, tex2=tex2, extra=None)
    edits = []

    def meshes():
        h = state["height"]
        v = np.stack([xs.ravel(), h.ravel(), ys.ravel()], 1).astype(np.float32)
        idx = (np.arange(G - 1)[:, None] * G + np.arange(G - 1)[None]).ravel()
        f = np.concatenate([np.stack([idx, idx + G, idx + 1], 1), np.stack([idx + 1, idx + G, idx + G + 1], 1)]).astype(np.uint32)
        uv = np.stack([xs.ravel() / G, ys.ravel() / G], 1).astype(np.float32)
        out = [("terrain", v, f, uv)]
        for k, rk in enumerate(state["rocks"] + ([state["extra"]] if state["extra"] is not None else [])):
            n = len(rk)
            ff = np.stack([np.arange(n - 2), np.arange(1, n - 1), np.arange(2, n)], 1).astype(np.uint32)
            out.append((f"rock{k}", rk, ff, (rk[:, :2] % 1).astype(np.float32)))
        return out

    def save(n, note):
        edits.append(note)
        ms = meshes()
        # GLB
        buf = bytearray(); views = []; acc = []; gmeshes = []; nodes = []
        def add_view(b, target=None):
            while len(buf) % 4: buf.append(0)
            views.append({"buffer": 0, "byteOffset": len(buf), "byteLength": len(b), **({"target": target} if target else {})})
            buf.extend(b); return len(views) - 1
        for k, (name, v, f, uv) in enumerate(ms):
            a0 = len(acc)
            acc.append({"bufferView": add_view(v.tobytes(), 34962), "componentType": 5126, "count": len(v), "type": "VEC3",
                        "min": v.min(0).tolist(), "max": v.max(0).tolist()})
            acc.append({"bufferView": add_view(uv.tobytes(), 34962), "componentType": 5126, "count": len(uv), "type": "VEC2"})
            acc.append({"bufferView": add_view(f.ravel().tobytes(), 34963), "componentType": 5125, "count": f.size, "type": "SCALAR"})
            gmeshes.append({"name": name, "primitives": [{"attributes": {"POSITION": a0, "TEXCOORD_0": a0 + 1}, "indices": a0 + 2,
                                                          "material": 0 if k == 0 else 1}]})
            nodes.append({"name": name, "mesh": k, "translation": node_pos[k] if k < len(node_pos) else [0, 0, 0]})
        imgs = []
        for t in (state["tex"], state["tex2"]):
            bio = io.BytesIO(); Image.fromarray(t).save(bio, "PNG", compress_level=6)
            imgs.append({"bufferView": add_view(bio.getvalue()), "mimeType": "image/png"})
        while len(buf) % 4: buf.append(0)
        gj = {"asset": {"version": "2.0", "generator": "takewhale-bench"}, "scene": 0,
              "scenes": [{"nodes": list(range(len(nodes)))}], "nodes": nodes, "meshes": gmeshes,
              "materials": [{"pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}},
                            {"pbrMetallicRoughness": {"baseColorTexture": {"index": 1}}}],
              "textures": [{"source": 0}, {"source": 1}], "images": imgs,
              "accessors": acc, "bufferViews": views, "buffers": [{"byteLength": len(buf)}]}
        js = json.dumps(gj, separators=(",", ":")).encode()
        js += b" " * (-len(js) % 4)
        with open(os.path.join(vdir("glb", n), "scene.glb"), "wb") as fo:
            fo.write(struct.pack("<III", 0x46546C67, 2, 12 + 8 + len(js) + 8 + len(buf)))
            fo.write(struct.pack("<II", len(js), 0x4E4F534A)); fo.write(js)
            fo.write(struct.pack("<II", len(buf), 0x004E4942)); fo.write(buf)
        # OBJ (geometry only, as a DCC text export)
        with open(os.path.join(vdir("obj", n), "scene.obj"), "w") as fo:
            base = 1
            for k, (name, v, f, uv) in enumerate(ms):
                off = np.array(node_pos[k] if k < len(node_pos) else [0, 0, 0], np.float32)
                fo.write(f"o {name}\n")
                np.savetxt(fo, v + off, fmt="v %.6f %.6f %.6f")
                np.savetxt(fo, uv, fmt="vt %.6f %.6f")
                np.savetxt(fo, f + base, fmt="f %d/%d %d/%d %d/%d".replace("%d/%d", "%d"))
                base += len(v)

    save(1, "first export: terrain (160k verts), 4 rock meshes, two PNG textures")
    h = state["height"].copy(); h[100:160, 200:260] += 4; state["height"] = h
    save(2, "sculpt: bump raised on the terrain (60x60 verts)")
    node_pos[2] = [5, 0, -3]
    save(3, "layout: rock1 moved (transform only)")
    t = state["tex"].copy(); paint(t, 84, 600, 600, 300, 300); state["tex"] = t
    save(4, "texture paint: 300x300 px patch on the terrain texture")
    state["extra"] = r.normal(0, 1, (15000, 3)).astype(np.float32) * [2, 4, 2] + [200, 12, 200]
    save(5, "add: a new rock mesh")
    rk = [x.copy() for x in state["rocks"]]; rk[0][:5000] *= 1.05; state["rocks"] = rk
    save(6, "model: part of rock0 reshaped (5,000 verts)")
    h = state["height"].copy(); h[250:330, 50:130] -= 3; state["height"] = h
    save(7, "sculpt: dip carved into the terrain")
    state["tex2"] = photo_like(1024, 1024, 85)
    save(8, "texture swap: rock texture replaced")
    node_pos[0] = [0, -1, 0]
    save(9, "layout: whole terrain lowered (transform only in GLB; every vertex line changes in OBJ)")
    t = state["tex"].copy(); paint(t, 86, 1500, 1200, 200, 200); state["tex"] = t
    save(10, "texture paint: second patch")
    log_edits("glb", edits)
    log_edits("obj", edits)


GENS = {"psd": gen_psd, "photo": gen_photo, "exr": gen_exr, "video": gen_video, "wav": gen_wav, "3d": gen_3d}
if __name__ == "__main__":
    for name in (sys.argv[2:] or GENS):
        print("generating", name, flush=True)
        GENS[name]()
