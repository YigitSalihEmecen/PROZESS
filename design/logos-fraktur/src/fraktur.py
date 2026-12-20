"""Broad-nib Fraktur, built as shapely geometry. Baseline y=0, x-height y=-100, y grows downward."""
from geo import *
from shapely.geometry import MultiPoint

ANG = 38
W = 22
HAIR = 2.6


def nibpath(pts, w=W, ang=ANG, t=HAIR, w1=None):
    """Minkowski sum of a polyline with a rotated rectangular nib (w wide, t thick); w can taper to w1."""
    ux, uy = math.cos(math.radians(ang)), -math.sin(math.radians(ang))
    vx, vy = -uy, ux
    n = max(1, len(pts) - 1)
    def corners(p, i):
        ww = w if w1 is None else w + (w1 - w) * i / n
        return [(p[0] + sx * ux * ww / 2 + sy * vx * t / 2, p[1] + sx * uy * ww / 2 + sy * vy * t / 2)
                for sx in (-1, 1) for sy in (-1, 1)]
    hulls = [MultiPoint(corners(a, i) + corners(b, i + 1)).convex_hull for i, (a, b) in enumerate(zip(pts, pts[1:]))]
    return unary_union(hulls)


def S(*rs, w=W, w1=None, ang=ANG, n=8):
    """Stroke from runs; each run is smoothed, joints between runs stay sharp (broken Fraktur curves)."""
    return nibpath(runs(*rs, n=n), w, ang, w1=w1)


def hair(pts, w0=0.6, w1=HAIR, smooth=True, n=10, swell=False):
    """Tapered hairline: thick end w1 at the start, fine end w0 (or swelling in the middle)."""
    p = catmull(pts, n) if smooth and len(pts) > 2 else list(pts)
    m = len(p) - 1
    segs = []
    for i, (a, b) in enumerate(zip(p, p[1:])):
        f = i / max(1, m - 1)
        r = (w0 + (w1 - w0) * math.sin(math.pi * f)) if swell else (w1 + (w0 - w1) * f)
        segs.append(LineString([a, b]).buffer(max(r, 0.3) / 2, 6))
    return unary_union(segs)


def dia(cx, cy, rx, ry=None):
    ry = rx if ry is None else ry
    return Polygon([(cx, cy - ry), (cx + rx, cy), (cx, cy + ry), (cx - rx, cy)])


def curl(cx, cy, r0, r1, a0, turns, flip=1, n=40):
    return [(cx + flip * (r0 + (r1 - r0) * i / n) * math.cos(math.radians(a0 + 360 * turns * i / n)),
             cy - (r0 + (r1 - r0) * i / n) * math.sin(math.radians(a0 + 360 * turns * i / n))) for i in range(n + 1)]


# ---------------- lowercase ----------------
def g_r():
    stem = S([(5, -95), (17, -85)], [(17, -85), (17, -17)], [(17, -17), (28, -6)], [(28, -6), (40, -15)])
    flag = S([(17, -76), (30, -92)], [(30, -92), (41, -83)], [(41, -83), (42, -76)], w=20)
    entry = hair([(5, -95), (-1, -86), (-5, -84)], 0.4, 2.6)
    return unary_union([stem, flag, entry]), 48


def bowl_left(x0=0):
    return S([(x0 + 31, -96), (x0 + 15, -85), (x0 + 8, -60), (x0 + 9, -26), (x0 + 19, -8), (x0 + 33, -4)])


def g_o():
    right = S([(31, -96), (45, -85)], [(45, -85), (47, -27)], [(47, -27), (33, -4)])
    return unary_union([bowl_left(), right, hair([(31, -96), (36, -106), (44, -110)], 0.5, 2.2)]), 58


def g_e():
    right = S([(31, -96), (45, -85)], [(45, -85), (45, -70)], [(45, -70), (13, -50)])
    flick = S([(33, -4), (46, -14)], w=18)
    return unary_union([bowl_left(), right, flick, hair([(46, -14), (50, -24)], 0.5, 2.2)]), 54


def g_z():
    top = S([(2, -86), (12, -95)], [(12, -95), (27, -86)], [(27, -86), (43, -97)], w=20)
    diag = nibpath([(43, -97), (14, -52)], 20, ang=ANG + 18)
    low = S([(14, -52), (32, -56), (46, -42), (49, -14), (42, 14), (26, 33), (10, 37)], [(10, 37), (1, 31)], w=21)
    tail = hair([(1, 31), (-5, 22), (-4, 12)], 0.6, 2.6)
    return unary_union([top, diag, low, tail, dia(-4, 9, 2.6, 3.6)]), 56


def g_s():
    top = S([(46, -91), (34, -99), (17, -95), (9, -81), (15, -67), (30, -55)])
    low = S([(30, -55), (45, -41), (49, -20), (41, -4), (23, 2), (8, -3)], [(8, -3), (1, -12)])
    term = hair([(46, -91), (49, -80), (46, -72)], 0.5, 2.4)
    return unary_union([top, low, term, dia(46, -70, 2.4, 3.2)]), 55


def g_longs():
    arch = S([(14, -118), (19, -137), (34, -149), (52, -146)], [(52, -146), (56, -136)], w=20)
    stem = S([(15, -128), (15, -10)], w=W)
    desc = S([(15, -10), (12, 16), (2, 38)], w=W, w1=5)
    spur = hair([(-3, -97), (15, -102)], 0.5, 2.6, smooth=False)
    return unary_union([arch, stem, desc, spur, dia(56, -128, 2.4, 3.2)]), 42


def g_eszett():
    arch = S([(14, -118), (20, -138), (37, -150), (56, -146), (63, -128), (56, -110), (40, -100)], w=20)
    stem = S([(15, -128), (15, -10)], w=W)
    desc = S([(15, -10), (12, 16), (2, 38)], w=W, w1=5)
    low = S([(40, -100), (57, -95), (66, -74), (66, -40), (58, -13), (43, -1), (29, -3)], w=21)
    spur = hair([(-3, -97), (15, -102)], 0.5, 2.6, smooth=False)
    tail = hair([(29, -3), (24, -12), (28, -20)], 0.5, 2.2)
    return unary_union([arch, stem, desc, low, spur, tail]), 72


# ---------------- decorated versal P (cap height 150) ----------------
def P_parts(swash=True):
    """returns (body, inline) — inline is the fine decoration to cut out of / draw over the body."""
    fork = hair([(-6, -92), (-2, -118), (12, -138), (34, -150)], 0.6, 3.4)
    stem = S([(36, -150), (28, -133), (26, -112)], [(26, -112), (26, -28)],
             [(26, -28), (22, -11), (12, -2)], [(12, -2), (-2, 0), (-12, -8)], w=27)
    bowl = S([(27, -108), (40, -133), (63, -147), (86, -142)], [(86, -142), (99, -124), (99, -102)],
             [(99, -102), (86, -84), (61, -73), (31, -75)], w=25)
    thorn = Polygon([(16, -78), (2, -66), (16, -58)])
    tail = hair([(-12, -8), (-19, -15), (-20, -26), (-13, -32), (-6, -28), (-7, -21), (-12, -20)], 0.5, 2.8)
    zier = hair([(64, -141), (63, -128), (63, -117)], 0.6, 2.6)
    orn = unary_union([dia(63, -108, 5.5, 8.5), dia(51, -108, 2, 2.6), dia(75, -108, 2, 2.6), dia(63, -92, 1.8, 2.4)])
    sw = hair([(-12, -8), (14, 9), (52, 12), (92, 1), (112, -14)], 0.4, 2.6, swell=True)
    extra = [sw, dia(114, -18, 2.2, 3)] if swash else []
    body = unary_union([fork, stem, bowl, thorn, tail, zier, orn] + extra)
    inline = unary_union([hair([(29, -122), (29.5, -40)], 1.6, 1.6, smooth=False),
                          hair([(56, -144), (63, -147), (86, -142)], 1.4, 1.4) ,
                          hair([(86, -142), (99, -124), (99, -108)], 1.4, 1.4, smooth=False)])
    return body, inline, 112


GLYPHS = {"r": g_r, "o": g_o, "e": g_e, "z": g_z, "s": g_s, "ſ": g_longs, "ß": g_eszett}
KERN = {("r", "o"): -4, ("o", "z"): -2, ("z", "e"): -2, ("e", "s"): -2, ("s", "s"): 0, ("e", "ß"): -2, ("e", "ſ"): -2, ("ſ", "s"): -6}


def fword(text, track=2):
    x, parts, prev = 0, [], None
    for ch in text:
        g, adv = GLYPHS[ch]()
        x += KERN.get((prev, ch), 0)
        parts.append(affinity.translate(g, x, 0))
        x += adv + track
        prev = ch
    return unary_union(parts)


def fP(swash=True):
    body, inline, adv = P_parts(swash)
    return body, inline
