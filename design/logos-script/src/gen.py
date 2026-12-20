import os, random
from glyphs import *

OUT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
H = 100
T = lambda g, dx, dy: affinity.translate(g, dx, dy)


def taper(pts, w0, w1):
    n = len(pts) - 1
    return unary_union([LineString([a, b]).buffer((w0 + (w1 - w0) * math.sin(math.pi * i / n)) / 2, 8) for i, (a, b) in enumerate(zip(pts, pts[1:]))])


def outline(g, o):
    return g.buffer(o, 8, join_style="round")


def plate_stack(shape, fill, o=3.5, sh=6, shadow=INK):
    ol = outline(shape, o)
    return [P(T(ol, sh, sh), shadow), P(ol, INK), P(shape, fill)]


# 01 ---------------------------------------------------------------
def emailschild():
    w, s = fit(frak("Prozess"), 0, 0, h=64)
    ww = w.bounds[2]
    W = ww + 96
    plate = rrect(5, 6, W - 16, 82, 14)
    inner = rrect(12, 13, W - 30, 68, 8).boundary.buffer(1.1)
    w = T(w, 46, 15)
    body = plate_stack(plate, BLUE) + [P(inner, CARD), P(w, CARD)]
    for cx in (27, W - 38):
        sc = Point(cx, 47).buffer(6.5, 16)
        slot = mono([(cx - 4, 50), (cx + 4, 44)], 1.8, cap="flat")
        body += [P(outline(sc, 1.6), INK), P(sc, CARD), P(slot, INK)]
    return W, body, "Prozess — Fraktur on a blue enamel plate"


# 02 ---------------------------------------------------------------
def kurrent_sig():
    w, s = fit(kurrent(), 6, 6, h=78)
    b = w.bounds
    under = taper(runs([(b[0] + 4, 90), (b[0] + 60, 87), (b[2] - 50, 83), (b[2] - 4, 78)]), 0.8, 4.2)
    cx, cy = b[2] + 9, 74
    dot = Point(cx, cy).buffer(7.5, 24)
    hl = Point(cx - 2.6, cy - 2.6).buffer(2.1, 12)
    W = cx + 14
    return W, [P(w, INK), P(under, INK), P(outline(dot, 2.2), INK), P(dot, RED), P(hl, CARD)], "Prozess — Kurrent signature with a red LED"


# 03 ---------------------------------------------------------------
def spiral(cx, cy, r0, r1, a0, turns, flip=1, n=60):
    return [(cx + flip * (r0 + (r1 - r0) * i / n) * math.cos(math.radians(a0 + 360 * turns * i / n)),
             cy - (r0 + (r1 - r0) * i / n) * math.sin(math.radians(a0 + 360 * turns * i / n))) for i in range(n + 1)]


def jugendstil():
    J = caps_jugend()
    J["Z"] = (J["Z"][0] + [[(6, -50), (26, -50)]], J["Z"][1])
    ends = lambda strokes: [Point(p).buffer(6.2, 12) for s_ in strokes for p in (s_[0], s_[-1]) if p[1] in (-100, 0)]
    glyphs = [(unary_union([mono(s_, 8.5) for s_ in J[c][0]] + ends(J[c][0])), J[c][1]) for c in "PROZESS"]
    w, s = fit(word(glyphs, 12), 0, 0, h=50)
    ww = w.bounds[2]
    x0 = 44
    W = x0 + ww + 44
    card = box(6, 8, W - 14, 86)
    for cx, cy in ((6, 8), (W - 14, 8), (6, 86), (W - 14, 86)):
        card = card.difference(Point(cx, cy).buffer(9, 24))
    w = T(w, x0, 22)
    curlL = spiral(26, 47, 11, 2.5, 270, 1.25, n=70)
    curlR = spiral(W - 34, 47, 11, 2.5, 270, 1.25, flip=-1, n=70)
    sw = lambda c, ex, d: catmull([(ex, 78.2), (c[0][0] + d * 6, 74), c[0]], 10)[:-1]
    whL = nib(sw(curlL, x0 - 2, 1) + curlL, 4.6, ang=75)
    whR = nib(sw(curlR, W - x0 - 10, -1) + curlR, 4.6, ang=105)
    rule = unary_union([box(x0 - 2, 77, W - x0 + 2 - 12, 79.4), box(x0 - 2, 15.6, W - x0 + 2 - 12, 18)])
    dots = unary_union([Point(26, 47).buffer(2.2, 12), Point(W - 34, 47).buffer(2.2, 12)])
    return W, plate_stack(card, YEL, o=3, sh=5) + [P(rule, INK), P(whL, BLUE), P(whR, BLUE), P(dots, RED), P(w, INK)], \
        "PROZESS — Jugendstil capitals in a cut-corner cartouche with whiplash curls"


# 04 ---------------------------------------------------------------
def bauhaus_glyphs():
    S = 12
    m = lambda pts: mono(pts, S, cap="flat", join="mitre")
    ring = lambda cx, cy: Point(cx, cy).buffer(24 + S / 2, 48).difference(Point(cx, cy).buffer(24 - S / 2, 48))
    g = {}
    g["p"] = (unary_union([m([(6, -60), (6, 34)]), ring(36, -30)]), 66)
    g["r"] = (m([(6, 0), (6, -36)] + arc(30, -36, 24, 180, 90)[1:] + [(40, -60)]), 42)
    g["o"] = (ring(30, -30), 60)
    g["z"] = (m([(0, -60), (46, -60), (2, 0), (48, 0)]).intersection(box(0, -70, 48, 10)), 52)
    g["e"] = (unary_union([m(arc(30, -30, 24, 0, 318)), m([(6, -30), (54, -30)])]), 62)
    g["s"] = (m(arc(22, -45, 15, 10, 270)[:-1] + arc(22, -15, 15, 90, -168)), 42)
    return g


def bauhaus():
    g = bauhaus_glyphs()
    parts, x = [], 0
    for c in "prozess":
        parts.append((T(g[c][0], x, 0), c))
        x += g[c][1] + 8
    allg = unary_union([p for p, _ in parts])
    bnd = allg.bounds
    s = 64 / (bnd[3] - bnd[1])
    tr = lambda q: T(affinity.scale(q, s, s, origin=(bnd[0], bnd[1])), 16 - bnd[0], 12 - bnd[1])
    inks = unary_union([tr(p) for p, c in parts if c != "o"])
    o = unary_union([tr(p) for p, c in parts if c == "o"])
    wb = tr(allg).bounds
    sq = box(wb[2] + 6, 12 + 60 * s - 12 * s, wb[2] + 6 + 12 * s, 12 + 60 * s)
    bar = box(16, 88, wb[2] + 6 + 12 * s, 94)
    W = wb[2] + 6 + 12 * s + 16
    return W, [P(bar, BLUE), P(inks, INK), P(o, RED), P(sq, INK)], "prozess — Bauhaus universal lowercase, red o"


# 05 ---------------------------------------------------------------
def albers():
    sq = box
    disc = lambda cx, cy, r: Point(cx, cy).buffer(r, 48)
    def half(cx, cy, r, a0, a1):
        return Polygon([(cx, cy)] + arc(cx, cy, r, a0, a1, 32)).buffer(0)
    G = 2
    L = {}
    bowlP = unary_union([sq(10 + G, -50, 20, -24), half(20, -37, 13, -90, 90)]).difference(disc(20, -37, 4.5))
    L["P"] = ([(sq(0, -50, 10, 0), INK), (bowlP, BLUE)], 36)
    legR = half(10 + G, 0, 22, 0, 90).difference(half(10 + G, 0, 9, 0, 90))
    L["R"] = ([(sq(0, -50, 10, 0), INK), (bowlP, INK), (legR, RED)], 38)
    st = unary_union([sq(0, -35, 30, -15), disc(15, -35, 15), disc(15, -15, 15)])
    hole = unary_union([sq(10, -35, 20, -15), disc(15, -35, 5), disc(15, -15, 5)])
    ring = st.difference(hole)
    L["O"] = ([(ring.intersection(sq(-1, -51, 15 - G / 2, 1)), INK), (ring.intersection(sq(15 + G / 2, -51, 31, 1)), RED)], 36)
    steps = unary_union([sq(21, -39, 30, -31), sq(10.5, -29, 19.5, -21), sq(0, -19, 9, -11)])
    L["Z"] = ([(sq(0, -50, 30, -41), INK), (steps, BLUE), (sq(0, -9, 30, 0), INK)], 36)
    L["E"] = ([(sq(0, -50, 10, 0), INK), (unary_union([sq(12, -50, 28, -41), sq(12, -29.5, 24, -20.5), sq(12, -9, 28, 0)]), INK)], 34)
    top = disc(15, -37.5, 12.5).difference(disc(15, -37.5, 4)).difference(sq(15, -37.5, 30, -24))
    bot = disc(15, -12.5, 12.5).difference(disc(15, -12.5, 4)).difference(sq(0, -26, 15, -12.5))
    L["S"] = ([(top.difference(sq(0, -26 + G / 2, 30, -24)), INK), (bot.difference(sq(0, -26, 30, -25 + G / 2)), BLUE)], 36)
    x, layers = 0, {}
    for c in "PROZESS":
        for g, col in L[c][0]:
            layers.setdefault(col, []).append(T(g, x, 0))
        x += L[c][1]
    allg = unary_union([g for v in layers.values() for g in v])
    b = allg.bounds
    s = 72 / (b[3] - b[1])
    tr = lambda q: T(affinity.scale(q, s, s, origin=(b[0], b[1])), 14 - b[0], 14 - b[1])
    body = []
    for col in (INK, BLUE, RED, YEL):
        if col in layers:
            u = tr(unary_union(layers[col]))
            if col == YEL:
                body.append(P(outline(u, 1.6), INK))
            body.append(P(u, col))
    W = tr(allg).bounds[2] + 14
    return W, body, "PROZESS — Albers-style Kombinationsschrift stencil"


# 06 ---------------------------------------------------------------
def apotheke():
    rest, s = fit(frak("rozess"), 0, 0, h=56)
    Pg, _ = fit(frak("P"), 0, 0, h=60)
    bx = 16
    blk = box(bx, 16, bx + 54, 80)
    Pg = T(Pg, bx + 27 - Pg.bounds[2] / 2 + 1, 18)
    rest = T(rest, bx + 64, 19)
    W = rest.bounds[2] + 36
    card = rrect(5, 6, W - 16, 82, 3)
    rules = unary_union([rrect(10, 11, W - 26, 72, 1).boundary.buffer(0.7), rrect(13, 14, W - 32, 66, 0).boundary.buffer(0.35)])
    diam = lambda cx, cy, r: Polygon([(cx, cy - r), (cx + r, cy), (cx, cy + r), (cx - r, cy)])
    orn = unary_union([diam(W - 25, 24, 3.2), diam(W - 25, 72, 3.2)])
    blk_shadow = T(blk, 3, 3)
    return W, plate_stack(card, CARD, o=3, sh=5) + [P(rules, INK), P(blk_shadow, INK), P(blk, RED), P(Pg, CARD), P(rest, INK), P(orn, RED)], \
        "Prozess — apothecary label with a red Fraktur initial"


# 07 ---------------------------------------------------------------
def typenschild():
    S = caps_slab()
    glyphs = [(unary_union([mono(s, 9, cap="flat" if i == 0 and c in "PRE" else "round") for i, s in enumerate(S[c])]), 56) for c in "PROZESS"]
    w, s = fit(word(glyphs, 6), 0, 0, h=40)
    W = w.bounds[2] + 104
    plate = rrect(5, 8, W - 16, 78, 6)
    w = T(w, 52, 27)
    rules = unary_union([box(44, 18, W - 55, 20.5), box(44, 73.5, W - 55, 76)])
    body = plate_stack(plate, YEL, o=3.2, sh=6)
    body += [P(rules, INK), P(w, INK)]
    for cx in (25, W - 36):
        for cy in (28, 66):
            r = Point(cx, cy).buffer(5, 16)
            body += [P(r, INK), P(Point(cx - 1.6, cy - 1.6).buffer(1.5, 8), CARD)]
    return W, body, "PROZESS — typewriter-slab capitals on a riveted nameplate"


# 08 ---------------------------------------------------------------
def holzschnitt():
    B = bernhard()
    w, s = fit(word([B[c] for c in "PROZESS"], 9), 0, 0, h=52)
    w = jitter(w.simplify(1.4), 1.0, 7, seed=7)
    W = w.bounds[2] + 52
    blockr = jitter(box(10, 10, W - 16, 86), 1.5, 9, seed=3)
    w = T(w, 25, 22)
    rnd = random.Random(11)
    gouges = []
    for i in range(9):
        x = rnd.uniform(20, W - 40)
        y = rnd.choice([rnd.uniform(14, 18.5), rnd.uniform(78.5, 82)])
        L = rnd.uniform(10, 26)
        gouges.append(Polygon([(x, y), (x + L * 0.5, y - 1.0), (x + L, y + 0.2), (x + L * 0.5, y + 1.0)]))
    cut = unary_union([w] + gouges)
    block = blockr.difference(cut)
    return W, [P(T(blockr, 4, 4), RED), P(block, INK)], "PROZESS — expressionist woodcut, cut out of an ink block"


# 09 ---------------------------------------------------------------
def schwabacher_band():
    w, s = fit(frak("Prozess", ang=33, smooth=True, scale_w=1.08), 0, 0, h=60)
    ww = w.bounds[2]
    bx0, bx1 = 30, 30 + ww + 40
    W = bx1 + 36
    band = box(bx0, 12, bx1, 76)
    tl = Polygon([(bx0 + 10, 26), (6, 26), (18, 52), (6, 90), (bx0 + 10, 90)])
    tr_ = Polygon([(bx1 - 10, 26), (W - 12, 26), (W - 24, 52), (W - 12, 90), (bx1 - 10, 90)])
    fl = Polygon([(bx0, 76), (bx0 + 10, 90), (bx0 + 10, 76)])
    fr = Polygon([(bx1, 76), (bx1 - 10, 90), (bx1 - 10, 76)])
    w = T(w, bx0 + 20, 15)
    body = []
    for tail in (tl, tr_):
        body += [P(T(outline(tail, 3), 5, 5), INK), P(outline(tail, 3), INK), P(tail, YEL)]
    body += [P(unary_union([fl, fr]), INK)]
    body += plate_stack(band, YEL, o=3, sh=5) + [P(w, INK)]
    return W, body, "Prozess — Schwabacher on a brewery ribbon"


# 10 ---------------------------------------------------------------
def sachplakat():
    B = bernhard()
    w, s = fit(word([B[c] for c in "PROZESS"], 5), 0, 0, h=50)
    W = w.bounds[2] + 52
    panel = box(6, 7, W - 14, 87)
    w = T(w, 22, 21)
    return W, plate_stack(panel, SKY, o=3, sh=6) + [P(T(w, 4, 4), RED), P(w, INK)], \
        "PROZESS — Sachplakat heavy capitals with an offset red print"


LOGOS = [("emailschild", emailschild), ("kurrent", kurrent_sig), ("jugendstil", jugendstil), ("bauhaus", bauhaus),
         ("kombination", albers), ("apotheke", apotheke), ("typenschild", typenschild), ("holzschnitt", holzschnitt),
         ("schwabacher", schwabacher_band), ("sachplakat", sachplakat)]

if __name__ == "__main__":
    import sys
    only = sys.argv[1:]
    meta = []
    for i, (name, fn) in enumerate(LOGOS, 1):
        if only and name not in only:
            continue
        W, body, title = fn()
        fn_ = f"logo-{i:02d}-{name}.svg"
        open(os.path.join(OUT, fn_), "w").write(svg(W, H, body, title))
        print(fn_, round(W), f"{W / H:.2f}:1", os.path.getsize(os.path.join(OUT, fn_)))


DESC = {
    "emailschild": ("Emailschild", "Broad-nib Fraktur in card-white on a blue enamel shop plate, with screws and a hard ink shadow."),
    "kurrent": ("Kurrent-Signatur", "Slanted pointed-pen script with looped ascenders and a ʒ-tail z, a tapered underline and a red LED dot."),
    "jugendstil": ("Jugendstil", "High-waisted Art Nouveau capitals with ball terminals and a crossed Ƶ, in a cut-corner cartouche with whiplash curls."),
    "bauhaus": ("Bauhaus-Universal", "1925-style geometric lowercase from circles and bars, a red o, a full stop and a blue rule."),
    "kombination": ("Kombinationsschrift", "Albers-style stencil capitals assembled from squares, quarter circles and circles, with a stepped Z."),
    "apotheke": ("Apotheke", "Apothecary label: a red Fraktur initial P, ink Fraktur text, double rules and diamond ornaments."),
    "typenschild": ("Typenschild", "Typewriter-slab monospaced capitals on a yellow riveted machine nameplate."),
    "holzschnitt": ("Holzschnitt", "Expressionist woodcut: chunky hand-cut capitals gouged out of an ink block, printed over a misregistered red block."),
    "schwabacher": ("Schwabacher-Band", "Rounder Schwabacher-style blackletter on a yellow brewery ribbon with folded swallowtails."),
    "sachplakat": ("Sachplakat", "Lucian-Bernhard-style heavy poster capitals in ink with an offset red print on a sky panel."),
}


def index():
    cards = []
    for i, (name, _) in enumerate(LOGOS, 1):
        f = f"logo-{i:02d}-{name}.svg"
        t, desc = DESC[name]
        cards.append(f'''<section class="card">
  <div class="big"><img src="{f}" alt="{t}"></div>
  <div class="meta">
    <div class="bar"><span class="pill">IN</span><img src="{f}" alt="" class="app"><span class="pill">BPM</span></div>
    <h2>{i:02d} · {t}</h2><p>{desc}</p><code>{f}</code>
  </div>
</section>''')
    html = f'''<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Prozess — early-1900s German logo studies</title>
<style>
  body{{margin:0;background:#F3EEE3;color:#121212;font:15px/1.45 -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif;padding:40px}}
  h1{{font-size:28px;margin:0 0 4px}} .sub{{color:#7D776C;margin:0 0 32px}}
  .grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(520px,1fr));gap:28px}}
  .card{{background:#FFFCF5;border:3px solid #121212;box-shadow:6px 6px 0 #121212;border-radius:10px;overflow:hidden}}
  .big{{height:210px;display:flex;align-items:center;justify-content:center;padding:20px;border-bottom:3px solid #121212;background:#F3EEE3}}
  .big img{{max-height:170px;max-width:100%}}
  .meta{{padding:16px 20px 20px}}
  .bar{{height:56px;border:2px solid #121212;border-radius:8px;background:#F3EEE3;display:flex;align-items:center;justify-content:space-between;padding:0 12px;margin-bottom:14px}}
  .app{{height:44px;max-width:220px}}
  .pill{{font:700 11px/1 ui-monospace,Menlo,monospace;border:2px solid #121212;border-radius:6px;padding:6px 8px;background:#FFFCF5}}
  h2{{font-size:17px;margin:0 0 4px}} p{{margin:0 0 8px}} code{{color:#7D776C;font-size:12px}}
</style></head><body>
<h1>Prozess — logo studies</h1>
<p class="sub">Ten wordmarks after early-1900s German lettering, hand-built as SVG paths. Each shown large and at app size (44 px tall) in a mock top bar.</p>
<div class="grid">
{chr(10).join(cards)}
</div></body></html>
'''
    open(os.path.join(OUT, "index.html"), "w").write(html)


index()
