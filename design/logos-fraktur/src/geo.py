import math, random
from shapely.geometry import Polygon, LineString, Point, box, MultiPolygon, GeometryCollection
from shapely.ops import unary_union
from shapely import affinity

INK, CREAM, CARD, BLUE, SKY, RED, YEL, MUTED = "#121212", "#F3EEE3", "#FFFCF5", "#2D5BFF", "#9EC1FF", "#FF442B", "#FFD024", "#7D776C"


def arc(cx, cy, r, a0, a1, n=None, ry=None):
    ry = r if ry is None else ry
    n = n or max(6, int(abs(a1 - a0) / 6))
    return [(cx + r * math.cos(math.radians(a0 + (a1 - a0) * i / n)),
             cy - ry * math.sin(math.radians(a0 + (a1 - a0) * i / n))) for i in range(n + 1)]


def catmull(pts, n=10):
    if len(pts) < 3:
        return list(pts)
    p = [pts[0]] + list(pts) + [pts[-1]]
    out = []
    for i in range(1, len(p) - 2):
        p0, p1, p2, p3 = p[i - 1], p[i], p[i + 1], p[i + 2]
        for k in range(n):
            t = k / n
            t2, t3 = t * t, t * t * t
            out.append(tuple(0.5 * ((2 * p1[j]) + (-p0[j] + p2[j]) * t + (2 * p0[j] - 5 * p1[j] + 4 * p2[j] - p3[j]) * t2
                                    + (-p0[j] + 3 * p1[j] - 3 * p2[j] + p3[j]) * t3) for j in (0, 1)))
    out.append(pts[-1])
    return out


def runs(*rs, n=10):
    """Join smoothed runs; joints between runs stay sharp."""
    out = []
    for r in rs:
        s = catmull(r, n)
        out += s if not out else s[1:]
    return out


def nib(pts, w, ang=40, hair=0.9):
    nx, ny = w / 2 * math.cos(math.radians(ang)), -w / 2 * math.sin(math.radians(ang))
    quads = []
    for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
        q = Polygon([(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)])
        if q.area > 1e-6:
            quads.append(q.buffer(0))
    quads.append(LineString(pts).buffer(hair))
    return unary_union(quads)


def mono(pts, w, cap="round", join="round", mitre=3):
    return LineString(pts).buffer(w / 2, cap_style=cap, join_style=join, mitre_limit=mitre)


def pen(pts, thin, thick, power=1.4):
    segs = []
    for (x0, y0), (x1, y1) in zip(pts, pts[1:]):
        L = math.hypot(x1 - x0, y1 - y0) or 1e-6
        down = max(0.0, (y1 - y0) / L) ** power
        segs.append(LineString([(x0, y0), (x1, y1)]).buffer((thin + (thick - thin) * down) / 2, 8))
    return unary_union(segs)


def shear(g, deg):
    return affinity.skew(g, xs=-deg, origin=(0, 0))


def word(glyphs, track=0):
    x, parts = 0, []
    for g, adv in glyphs:
        parts.append(affinity.translate(g, x, 0))
        x += adv + track
    return unary_union(parts)


def fit(g, x, y, w=None, h=None, anchor="center"):
    """Scale g uniformly to fit in w x h box at (x,y), centered."""
    b = g.bounds
    gw, gh = b[2] - b[0], b[3] - b[1]
    s = min(w / gw if w else 1e9, h / gh if h else 1e9)
    g = affinity.scale(g, s, s, origin=(b[0], b[1]))
    g = affinity.translate(g, -b[0], -b[1])
    ox = x + ((w or gw * s) - gw * s) / 2
    oy = y + ((h or gh * s) - gh * s) / 2
    return affinity.translate(g, ox, oy), s


def polys(g):
    if g.is_empty:
        return []
    if isinstance(g, Polygon):
        return [g]
    if hasattr(g, "geoms"):
        out = []
        for sub in g.geoms:
            out += polys(sub)
        return out
    return []


def d(g, prec=1, simp=0.12):
    g = g.simplify(simp) if simp else g
    f = lambda v: f"{v:.{prec}f}".rstrip("0").rstrip(".")
    out = []
    for p in polys(g):
        for ring in [p.exterior] + list(p.interiors):
            c = list(ring.coords)[:-1]
            if len(c) < 3:
                continue
            out.append("M" + " ".join(f"{f(x)} {f(y)}" for x, y in c) + "Z")
    return "".join(out)


def P(g, fill, extra=""):
    return f'<path fill="{fill}" fill-rule="evenodd" d="{d(g)}"{extra}/>' if not g.is_empty else ""


def svg(w, h, body, title):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.0f} {h:.0f}" width="{w:.0f}" height="{h:.0f}" '
            f'role="img" aria-label="{title}">\n<title>{title}</title>\n' + "\n".join(b for b in body if b) + "\n</svg>\n")


def svg_vb(vb, body, title):
    x, y, w, h = vb
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x:.1f} {y:.1f} {w:.1f} {h:.1f}" width="{w:.0f}" height="{h:.0f}" '
            f'role="img" aria-label="{title}">\n<title>{title}</title>\n' + "\n".join(b for b in body if b) + "\n</svg>\n")


def rrect(x, y, w, h, r):
    return box(x + r, y + r, x + w - r, y + h - r).buffer(r, 16) if r else box(x, y, x + w, y + h)


def jitter(g, amt, step, seed=1):
    rnd = random.Random(seed)
    out = []
    for p in polys(g):
        def jr(ring):
            ls = LineString(ring.coords).segmentize(step)
            c = list(ls.coords)[:-1]
            return [(x + rnd.uniform(-amt, amt), y + rnd.uniform(-amt, amt)) for x, y in c]
        out.append(Polygon(jr(p.exterior), [jr(i) for i in p.interiors]).buffer(0))
    return unary_union(out)
