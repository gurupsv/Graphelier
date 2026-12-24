"""The app icon: a routed "G" with the agent spark, on the editor canvas, in a light and a dark appearance.

Run `python3 assets/icon/make.py` after a change (needs Pillow; AppIcon.icns is only rebuilt on a Mac). Writes
dock-{light,dark}.png (window and Dock), logo-{light,dark}.png (top bar) and AppIcon.icns (the macOS bundle)."""
import math, os, shutil, subprocess, tempfile
from PIL import Image, ImageDraw, ImageFilter, ImageChops

HERE = os.path.dirname(os.path.abspath(__file__))
S = 2048; k = S/1024

def rgb(h): return tuple(int(h[i:i+2], 16) for i in (1, 3, 5))
def mix(stops, t):
    t = min(1, max(0, t)); n = len(stops)-1; i = min(int(t*n), n-1); f = t*n-i
    return tuple(round(a+(b-a)*f) for a, b in zip(rgb(stops[i]), rgb(stops[i+1])))
def pt(a, r=232, c=(512, 512)):
    return (c[0]+r*math.cos(math.radians(a)), c[1]+r*math.sin(math.radians(a)))
def arc(a0, a1, r=232, n=240): return [pt(a0+(a1-a0)*i/n, r) for i in range(n+1)]
def seg(p, q, n=80): return [(p[0]+(q[0]-p[0])*i/n, p[1]+(q[1]-p[1])*i/n) for i in range(n+1)]
def bez(p0, p1, p2, p3, n=100):
    return [tuple((1-t)**3*a+3*(1-t)**2*t*b+3*(1-t)*t*t*c+t**3*d for a, b, c, d in zip(p0, p1, p2, p3))
            for t in (i/n for i in range(n+1))]
def G(r=232): return arc(-48, -360, r) + seg(pt(0, r), (512, 512))

def layer(): return Image.new("RGBA", (S, S), (0, 0, 0, 0))
def box(x, y, r): return [(x-r)*k, (y-r)*k, (x+r)*k, (y+r)*k]
def gradient(stops, angle=90):
    n = 256
    g = Image.new("RGB", (n, n)); a = math.radians(angle); c, s = math.cos(a), math.sin(a)
    span = abs(c)+abs(s)
    g.putdata([mix(stops, ((x/(n-1)-.5)*c+(y/(n-1)-.5)*s)/span+.5) for y in range(n) for x in range(n)])
    return g.resize((S, S))
def tile_mask():
    m = Image.new("L", (S, S), 0)
    ImageDraw.Draw(m).rounded_rectangle([100*k, 100*k, 924*k, 924*k], radius=185*k, fill=255)
    return m
def tile(stops, angle=90):
    im = layer(); im.paste(gradient(stops, angle), (0, 0), tile_mask()); return im
def fill(mask, paint):
    im = Image.new("RGB", (S, S), rgb(paint)).convert("RGBA") if isinstance(paint, str) else paint.convert("RGBA")
    im.putalpha(mask); return im
def stroke(path, w, m=None):
    m = m or Image.new("L", (S, S), 0); d = ImageDraw.Draw(m)
    for x, y in path: d.ellipse(box(x, y, w/2), fill=255)
    p = [(x*k, y*k) for x, y in path]; d.line(p, fill=255, width=round(w*k), joint="curve")
    return m
def disc(p, r):
    m = Image.new("L", (S, S), 0); ImageDraw.Draw(m).ellipse(box(*p, r), fill=255); return m
def square(p, r, rad):
    m = Image.new("L", (S, S), 0); ImageDraw.Draw(m).rounded_rectangle(box(*p, r), radius=rad*k, fill=255); return m
def star(p, r):  # four-point sparkle
    pts = []
    for i in range(400):
        a = math.tau*i/400; c, s = math.cos(a), math.sin(a)
        pts.append(((p[0]+r*math.copysign(abs(c)**3, c))*k, (p[1]+r*math.copysign(abs(s)**3, s))*k))
    m = Image.new("L", (S, S), 0); ImageDraw.Draw(m).polygon(pts, fill=255); return m
def cast(im, mask, colour="#000000", blur=26, dy=18, alpha=.35):  # soft shadow or glow
    a = mask.point(lambda v: round(v*alpha)).filter(ImageFilter.GaussianBlur(blur*k))
    a = ImageChops.offset(a, 0, round(dy*k))
    im.alpha_composite(fill(ImageChops.multiply(a, tile_mask()), colour))
def put(im, mask, paint, **shadow):
    if shadow: cast(im, mask, **shadow)
    im.alpha_composite(fill(mask, paint))
FLOW = ["#5EE6B0", "#4FB8FF", "#9B6BFF"]
NIGHT = ["#2A2545", "#141122"]
DAY = ["#FFFFFF", "#EDE9FA"]

def grid(im, colour):
    dots = layer(); d = ImageDraw.Draw(dots)
    for x in range(170, 900, 57):
        for y in range(170, 900, 57): d.ellipse(box(x, y, 5), fill=colour)
    dots.putalpha(ImageChops.multiply(dots.getchannel("A"), tile_mask())); im.alpha_composite(dots)

def routed():
    turn = lambda c, a0, a1: [pt(a0+(a1-a0)*i/40, 90, c) for i in range(41)]
    return (seg((720, 310), (380, 310)) + turn((380, 400), 270, 180) + seg((290, 400), (290, 624))
            + turn((380, 624), 180, 90) + seg((380, 714), (632, 714)) + turn((632, 624), 90, 0)
            + seg((722, 624), (722, 512)) + seg((722, 512), (512, 512)))

def icon(dark, small=False):
    """`small` drops the dots and step cards and thickens what is left, for sizes where they would blur."""
    im = tile(NIGHT if dark else DAY)
    if not small:
        grid(im, (255, 255, 255, 34) if dark else (89, 57, 202, 60))
    path = stroke(routed(), 80 if small else 54)
    if dark:
        cast(im, path, "#7B6CFF", blur=34, dy=0, alpha=.8); put(im, path, gradient(FLOW, 45))
    else:
        put(im, path, gradient(["#8B5CF6", "#5939CA", "#2B73B0"], 45), colour="#3B2580", alpha=.3)
    if not small:
        colours = ("#9B6BFF", "#4FB8FF") if dark else ("#8B5CF6", "#2F8FD0")
        shadow = {"alpha": .5} if dark else {"colour": "#2A1A66", "alpha": .4}
        for p, c in zip(((720, 310), (290, 512)), colours):
            put(im, square(p, 70, 25), "#FFFFFF", **shadow); put(im, square(p, 35, 11), c)
    colour, halo = ("#FFFFFF", "#C9B6FF") if dark else ("#6D4AE0", "#B79CFF")
    put(im, star((508, 512), 170 if small else 132), colour, colour=halo, blur=24, dy=0, alpha=1)
    return im

def sized(im, n): return im.resize((n, n), Image.LANCZOS)

def main():
    for dark, name in ((True, "dark"), (False, "light")):
        sized(icon(dark), 512).save(os.path.join(HERE, f"dock-{name}.png"), optimize=True)
        tile_only = icon(dark, small=True).crop(tuple(round(v*k) for v in (100, 100, 924, 924)))
        sized(tile_only, 128).save(os.path.join(HERE, f"logo-{name}.png"), optimize=True)
    # The bundle holds one appearance only (Finder cannot switch): the dark one.
    if shutil.which("iconutil"):
        full, plain = icon(True), icon(True, small=True)
        with tempfile.TemporaryDirectory() as tmp:
            out = os.path.join(tmp, "AppIcon.iconset"); os.mkdir(out)
            for pts in (16, 32, 128, 256, 512):
                for scale, suffix in ((1, ""), (2, "@2x")):
                    px = pts*scale
                    sized(plain if px <= 32 else full, px).save(os.path.join(out, f"icon_{pts}x{pts}{suffix}.png"))
            subprocess.run(["iconutil", "-c", "icns", out, "-o", os.path.join(HERE, "AppIcon.icns")], check=True)

if __name__ == "__main__":
    main()
