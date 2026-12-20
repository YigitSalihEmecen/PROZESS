import os, sys, random
from fraktur import *

OUT = sys.argv[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("-") else os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
T = lambda g, dx, dy: affinity.translate(g, dx, dy)


def outline(g, o):
    return g.buffer(o, 8, join_style="round")


def plate_stack(shape, fill, o=3, sh=5):
    ol = outline(shape, o)
    return [P(T(ol, sh, sh), INK), P(ol, INK), P(shape, fill)]


def place(g, x, y, h=None, w=None):
    """scale uniformly so g's height is h (or width w), top-left at (x, y); returns geometry and scale."""
    b = g.bounds
    s = h / (b[3] - b[1]) if h else w / (b[2] - b[0])
    g = affinity.scale(g, s, s, origin=(b[0], b[1]))
    return T(g, x - b[0], y - b[1]), s


def word_at(text, x, top, xh):
    """Place a lowercase word so its x-height is xh units and the x-height line sits at `top`."""
    g = fword(text)
    s = xh / 100
    g = affinity.scale(g, s, s, origin=(0, 0))
    return T(g, x - g.bounds[0], top + xh), s


def P_initial(full=True, swash=False):
    body, inline = fP(swash)
    if not full:
        body, inline = P_word()
    return body, inline


def P_word():
    """Compact versal P for use inside a word (no swash, fewer ornaments)."""
    fork = hair([(-6, -92), (-2, -118), (12, -138), (34, -150)], 0.6, 3.4)
    stem = S([(36, -150), (28, -133), (26, -112)], [(26, -112), (26, -28)],
             [(26, -28), (22, -11), (12, -2)], [(12, -2), (-2, 0), (-12, -8)], w=27)
    bowl = S([(27, -108), (40, -133), (63, -147), (86, -142)], [(86, -142), (99, -124), (99, -102)],
             [(99, -102), (86, -84), (61, -73), (31, -75)], w=25)
    thorn = Polygon([(16, -78), (2, -66), (16, -58)])
    orn = dia(63, -110, 4.5, 7)
    return unary_union([fork, stem, bowl, thorn, orn]), hair([(29, -122), (29.5, -40)], 1.6, 1.6, smooth=False)


def led(cx, cy, r):
    dot = Point(cx, cy).buffer(r, 24)
    return [P(outline(dot, max(0.9, r * 0.28)), INK), P(dot, RED), P(Point(cx - r * 0.35, cy - r * 0.35).buffer(r * 0.28, 12), CARD)]


def initial_in_block(blk, pad, full=True, clip=True):
    """P inside a block: returns (inside, outside) geometry, P fitted to the block height."""
    body, inline = P_initial(full)
    g = body.difference(inline)
    b = blk.bounds
    gb = g.bounds
    s = min((b[3] - b[1] - 2 * pad) / (gb[3] - gb[1]), (b[2] - b[0] - 2 * pad) / (gb[2] - gb[0]))
    g = affinity.scale(g, s, s, origin=(0, 0))
    gb = g.bounds
    g = T(g, (b[0] + b[2]) / 2 - (gb[0] + gb[2]) / 2, (b[1] + b[3]) / 2 - (gb[1] + gb[3]) / 2)
    return (g.intersection(blk), g.difference(blk)) if clip else (g, None)


# A ---------------------------------------------------------------
def filigran():
    xh = 36
    bx, by, bs = 17, 15, 66
    blk = box(bx, by, bx + 58, by + bs)
    rest, _ = word_at("rozess", bx + 69, 28, xh)
    W = rest.bounds[2] + 40
    card = rrect(5, 6, W - 16, 86, 3)
    rules = unary_union([rrect(10, 11, W - 26, 76, 1).boundary.buffer(0.75), rrect(13.5, 14.5, W - 33, 69, 0).boundary.buffer(0.35)])
    pin, pout = initial_in_block(blk, 5)
    frame = box(bx + 2.6, by + 2.6, bx + 58 - 2.6, by + bs - 2.6).boundary.buffer(0.4)
    xr = W - 25
    orn = unary_union([dia(xr, 48, 3.4, 5), dia(xr, 30, 1.8, 2.6), dia(xr, 66, 1.8, 2.6)])
    chain = unary_union([hair([(xr, 33.5), (xr, 42.5)], 0.5, 0.9, smooth=False, swell=True),
                         hair([(xr, 53.5), (xr, 62.5)], 0.5, 0.9, smooth=False, swell=True)])
    ix0, iy0, ix1, iy1 = 13.5, 14.5, W - 19.5, 83.5
    corners = unary_union([Point(cx, cy).buffer(6.5, 32).boundary.buffer(0.35).intersection(box(ix0, iy0, ix1, iy1))
                           for cx, cy in ((ix1, iy0), (ix1, iy1))] +
                          [dia(ix1 - 2.6, iy0 + 2.6, 1.3), dia(ix1 - 2.6, iy1 - 2.6, 1.3)])
    return W, 100, plate_stack(card, CARD) + [P(rules, INK), P(T(blk, 3, 3), INK), P(blk, RED), P(frame, CARD),
                                          P(pin, CARD), P(pout, INK), P(rest, INK), P(orn, RED),
                                          P(unary_union([chain, corners]), INK)], \
        "Prozess — apothecary label, decorated Fraktur versal and filigree"


# B ---------------------------------------------------------------
def holzstich():
    xh = 35
    bx, by, bw, bh = 15, 12, 64, 72
    blk = box(bx, by, bx + bw, by + bh)
    rest, _ = word_at("rozeß", bx + bw + 10, 33, xh)
    W = rest.bounds[2] + 30
    card = jitter(box(6, 8, W - 12, 88), 0.5, 6, seed=4)
    rules = unary_union([box(bx + bw + 6, 17, W - 18, 19), box(bx + bw + 6, 21, W - 18, 21.6),
                         box(bx + bw + 6, 79, W - 18, 81), box(bx + bw + 6, 76.4, W - 18, 77)])
    pin, pout = initial_in_block(blk, 6)
    border = outline(blk, 2.2).difference(blk)
    eng = box(bx + 3.2, by + 3.2, bx + bw - 3.2, by + bh - 3.2).boundary.buffer(0.45)
    hatch = unary_union([box(bx + 4.5, by + 5 + i * 2.4, bx + bw - 4.5, by + 5.6 + i * 2.4) for i in range(int((bh - 10) / 2.4) + 1)])
    halo = outline(pin, 2.4)
    hatch = hatch.intersection(box(bx + 4, by + 4, bx + bw - 4, by + bh - 4)).difference(halo)
    ex0, ey0, ex1, ey1 = bx + 3.2, by + 3.2, bx + bw - 3.2, by + bh - 3.2
    vine = unary_union([Point(cx, cy).buffer(6, 32).boundary.buffer(0.45).intersection(box(ex0, ey0, ex1, ey1))
                        for cx, cy in ((ex0, ey0), (ex1, ey0), (ex0, ey1), (ex1, ey1))] +
                       [dia(cx + 2.4 * sx, cy + 2.4 * sy, 1.2) for cx, cy, sx, sy in
                        ((ex0, ey0, 1, 1), (ex1, ey0, -1, 1), (ex0, ey1, 1, -1), (ex1, ey1, -1, -1))])
    pk = outline(pin, 1.1)
    return W, 100, [P(T(outline(card, 1.6), 4, 4), RED), P(outline(card, 1.6), INK), P(card, CARD), P(rules.difference(outline(rest, 2.2)), INK),
                    P(blk, RED), P(hatch, CARD), P(eng, CARD), P(vine.difference(halo), CARD),
                    P(pk.intersection(blk), INK), P(pin, CARD), P(pout, INK), P(border, INK), P(rest, INK),
                    P(unary_union([dia(W - 22, 49, 2.6, 3.4), dia(bx + bw + 6, 49, 2, 2.6)]), RED)], \
        "Prozeß — woodcut initial block with engraved hatching, ß ligature"


def solid(g, m=0.9):
    """Open then close by m: drops strokes and slits thinner than 2m (min feature size for small renders)."""
    return g.buffer(-m, 8).buffer(2 * m, 8).buffer(-m, 8)


HATCH = 3


def holzstich_simple():
    """06b simplified for a ~144 px tall slot: min stroke/gap ~1.8 units, no hatching or corner vines, tight crop."""
    xh = 36
    bx, by, bw, bh = 13, 10, 62, 74
    blk = box(bx, by, bx + bw, by + bh)
    g = fword("rozeß", track=5)
    s = xh / 100
    g = affinity.scale(g, s, s, origin=(0, 0))
    rest = solid(T(g, bx + bw + 9 - g.bounds[0], 32 + xh).buffer(0.5, 8))
    W = rest.bounds[2] + 17
    card = jitter(box(5, 6, W - 6, 88), 1.0, 22, seed=7)
    x0, x1 = bx + bw + 5, W - 12
    rules = unary_union([box(x0, 13.5, x1, 16.3), box(x0, 19, x1, 20.9),
                         box(x0, 78.1, x1, 80), box(x0, 82.7, x1, 85.5)])
    body, _ = P_word()
    fork = hair([(-6, -92), (-2, -118), (12, -138), (34, -150)], 5, 9)
    gp = unary_union([body, fork, dia(63, -110, 9, 13)])
    b, gb = blk.bounds, gp.bounds
    k = min((bh - 18) / (gb[3] - gb[1]), (bw - 18) / (gb[2] - gb[0]))
    gp = affinity.scale(gp, k, k, origin=(0, 0))
    gb = gp.bounds
    gp = solid(T(gp, bx + bw / 2 - (gb[0] + gb[2]) / 2 + 1, by + bh / 2 - (gb[1] + gb[3]) / 2).buffer(0.3, 8))
    pin = gp.intersection(blk)
    border = outline(blk, 2.6).difference(blk)
    ex0, ey0, ex1, ey1 = bx + 4.2, by + 4.2, bx + bw - 4.2, by + bh - 4.2
    eng = box(ex0, ey0, ex1, ey1).boundary.buffer(1)
    hatch = unary_union([box(ex0, ey1 - 5.2 - i * 4.2, ex1, ey1 - 3.2 - i * 4.2) for i in range(HATCH)])
    eng = solid(unary_union([eng, hatch]).difference(outline(pin, 3.4)), 0.8)
    ol = outline(card, 2.2)
    body = [P(T(ol, 4, 4), RED), P(ol, INK), P(card, CARD), P(rules.difference(outline(rest, 2.4)), INK),
            P(blk, RED), P(eng, CARD), P(outline(pin, 1.9).intersection(blk), INK), P(pin, CARD), P(border, INK),
            P(rest, INK), P(unary_union([dia(W - 16, 49, 3, 4.2), dia(x0 + 1, 49, 2.4, 3.4)]), RED)]
    allg = unary_union([T(ol, 4, 4), ol, border])
    x_, y_, X_, Y_ = allg.bounds
    pad = 2
    return body, (x_ - pad, y_ - pad, X_ - x_ + 2 * pad, Y_ - y_ + 2 * pad), \
        "Prozeß — woodcut initial block, simplified for small sizes"


# C ---------------------------------------------------------------
def emaille():
    xh = 36
    bx, by, bw, bh = 24, 18, 54, 62
    blk = rrect(bx, by, bw, bh, 4)
    rest, _ = word_at("rozess", bx + bw + 9, 28, xh)
    W = rest.bounds[2] + 44
    plate = rrect(5, 6, W - 16, 86, 16)
    inner = rrect(11, 12, W - 28, 74, 11).boundary.buffer(0.9)
    pin, pout = initial_in_block(blk, 6)
    frame = outline(blk, 2.4).difference(blk)
    cream_line = rrect(bx + 3, by + 3, bw - 6, bh - 6, 2).boundary.buffer(0.55)
    body = plate_stack(plate, CARD, o=3.2, sh=6) + [P(inner, INK), P(blk, RED), P(cream_line, CARD), P(frame, INK),
                                                    P(pin, CARD), P(pout, INK), P(rest, INK)]
    for cx in (W - 27,):
        for cy in (24, 74):
            sc = Point(cx, cy).buffer(4.2, 16)
            slot = mono([(cx - 2.6, cy + 1.8), (cx + 2.6, cy - 1.8)], 1.2, cap="flat")
            body += [P(outline(sc, 1.2), INK), P(sc, CREAM), P(slot, INK)]
    body.append(P(dia(W - 27, 49, 3, 4), RED))
    return W, 100, body, "Prozess — enamel sign with a framed red Fraktur initial"


# D ---------------------------------------------------------------
def medaillon():
    W, H = 170, 156
    cx, cy, R = W / 2 - 3, 50, 40
    disc = Point(cx, cy).buffer(R, 64)
    ring_o = Point(cx, cy).buffer(R + 3, 64)
    beads = unary_union([dia(cx + (R + 7.5) * math.cos(math.radians(a)), cy - (R + 7.5) * math.sin(math.radians(a)), 1.5, 1.5)
                         for a in range(0, 360, 15) if not (225 < a < 315)])
    body_, inline = fP()
    g = body_.difference(inline)
    s = 2 * (R - 8) / 166
    g = affinity.scale(g, s, s, origin=(0, 0))
    gb = g.bounds
    g = T(g, cx - (gb[0] + gb[2]) / 2 + 2, cy - (gb[1] + gb[3]) / 2)
    pin, pout = g.intersection(disc), g.difference(disc)
    hair_ring = Point(cx, cy).buffer(R - 3.2, 64).boundary.buffer(0.4)
    wd = fword("rozeſs")
    pw, pin_ = P_word()
    word = unary_union([pw.difference(pin_), T(wd, 104, 0)])
    band = box(14, 92, W - 20, 142)
    wb = word.bounds
    s2 = min(44 / (wb[3] - wb[1]), (W - 64) / (wb[2] - wb[0]))
    word = affinity.scale(word, s2, s2, origin=(0, 0))
    wb = word.bounds
    word = T(word, (14 + W - 20) / 2 - (wb[0] + wb[2]) / 2, 119 - (wb[1] + wb[3]) / 2)
    rules = unary_union([box(20, 97.5, W - 26, 98.3), box(20, 135.7, W - 26, 136.5)])
    out = plate_stack(band, CARD, o=3, sh=5)
    out += [P(rules.difference(outline(word, 1.8)), INK), P(word, INK)]
    out += [P(T(ring_o, 4, 4).buffer(3), INK), P(ring_o.buffer(3), INK), P(ring_o, CARD), P(beads, RED), P(disc, RED),
            P(hair_ring, CARD), P(pin, CARD), P(pout, INK)]
    out += [P(unary_union([dia(24, 117, 2.6, 3.4), dia(W - 30, 117, 2.6, 3.4)]), RED)]
    return W, H, out, "Prozeſs — stamp medallion with a large decorated P and the word beneath"


# E ---------------------------------------------------------------
def banderole():
    xh = 35
    body_, inline = fP(True)
    g = body_.difference(inline)
    Pg, s = place(g, 20, 11, h=78)
    rest, _ = word_at("rozess", Pg.bounds[0] + 100 * s + 11, 30, xh)
    W = rest.bounds[2] + 52
    notch = 10
    banner = Polygon([(6, 8), (W - 12, 8), (W - 12 - notch, 48), (W - 12, 88), (6, 88), (6 + notch, 48)])
    x0, x1 = 22, W - 30
    rules = unary_union([box(x0, 14, x1, 16), box(x0, 18, x1, 18.6), box(x0, 80, x1, 82), box(x0, 77.4, x1, 78)])
    dots = unary_union([dia(x1 + 4, 15, 2.2, 2.2), dia(x1 + 4, 81, 2.2, 2.2), dia(x0 - 4, 15, 2.2, 2.2), dia(x0 - 4, 81, 2.2, 2.2)])
    out = plate_stack(banner, CARD, o=3, sh=5) + [P(rules.difference(outline(unary_union([Pg, rest]), 1.8)), INK), P(dots, INK), P(Pg, RED), P(rest, INK)]
    out += led(W - 33, 48, 3.6)
    return W, 100, out, "Prozess — banderole label with ornamental rules and a red LED"


LOGOS = [("a", "filigran", filigran), ("b", "holzstich", holzstich), ("c", "emaille", emaille),
         ("d", "medaillon", medaillon), ("e", "banderole", banderole)]

DESC = {
    "filigran": ("Filigran", "Logo 06 refined: decorated Fraktur versal P (inline, thorn, pendant diamonds) in the red block, richer broad-nib lowercase, filigree corners and a diamond pendant chain."),
    "holzstich": ("Holzstich", "Woodcut initial: red block with cream engraved hatching and vine scrolls, ink-cut P, hand-cut card and the ß ligature: Prozeß."),
    "emaille": ("Emaille", "Enamel shop sign: rounded plate, inner rule, screws, and the red initial framed in ink with a cream enamel line."),
    "medaillon": ("Medaillon", "Stamp: beaded red medallion with the large decorated P over a label band spelling Prozeſs with the long ſ."),
    "banderole": ("Banderole", "Swallowtail label: free-standing red versal with its swash, double rules with diamonds, and a small red LED."),
}


def index(files):
    cards = []
    for f, key in files:
        t, desc = DESC[key]
        cards.append(f'''<section class="card">
  <div class="big"><img src="{f}" alt="{t}"></div>
  <div class="meta">
    <div class="bar"><span class="pill">IN · OUT</span><span class="pill">120 BPM</span><img src="{f}" alt="" class="app"><span class="pill">REC</span></div>
    <h2>{f[5:8]} · {t}</h2><p>{desc}</p><code>{f}</code>
  </div>
</section>''')
    html = f'''<!DOCTYPE html>
<html lang="en"><head><meta charset="utf-8"><title>Prozess — Fraktur logo studies after 06</title>
<style>
  body{{margin:0;background:#F3EEE3;color:#121212;font:15px/1.45 -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif;padding:40px}}
  h1{{font-size:28px;margin:0 0 4px}} .sub{{color:#7D776C;margin:0 0 32px;max-width:760px}}
  .grid{{display:grid;grid-template-columns:repeat(auto-fill,minmax(560px,1fr));gap:28px}}
  .card{{background:#FFFCF5;border:3px solid #121212;box-shadow:6px 6px 0 #121212;border-radius:10px;overflow:hidden}}
  .big{{height:280px;display:flex;align-items:center;justify-content:center;padding:20px;border-bottom:3px solid #121212;background:#F3EEE3}}
  .big img{{height:220px;width:auto;max-width:100%;object-fit:contain}}
  .meta{{padding:16px 20px 20px}}
  .bar{{height:56px;border:2px solid #121212;border-radius:8px;background:#F3EEE3;display:grid;grid-template-columns:auto auto 1fr auto;gap:10px;align-items:center;padding:0 12px;margin-bottom:14px}}
  .app{{height:44px;max-width:220px;justify-self:center}}
  .pill{{font:700 11px/1 ui-monospace,Menlo,monospace;border:2px solid #121212;border-radius:6px;padding:6px 8px;background:#FFFCF5}}
  h2{{font-size:17px;margin:0 0 4px}} p{{margin:0 0 8px}} code{{color:#7D776C;font-size:12px}}
  .ref{{display:flex;gap:16px;align-items:center;margin:0 0 28px;color:#7D776C}} .ref img{{height:60px}}
</style></head><body>
<h1>Prozess — Fraktur studies after 06 · Apotheke</h1>
<p class="sub">Five variations on the apothecary label with a fuller broad-nib Fraktur: lozenge heads and feet, hairline entries, a decorated versal P, ß and long ſ forms. Each is shown large and at app size (44 px tall) in a mock top bar. All letterforms are hand-built SVG paths.</p>
<div class="ref"><img src="../logos-script/logo-06-apotheke.svg" alt="06 Apotheke"><span>Reference: 06 · Apotheke</span></div>
<div class="grid">
{chr(10).join(cards)}
</div></body></html>
'''
    open(os.path.join(OUT, "index.html"), "w").write(html)


if __name__ == "__main__":
    only = [a for a in sys.argv[2:]]
    os.makedirs(OUT, exist_ok=True)
    files = []
    for letter, name, fn in LOGOS:
        f = f"logo-06{letter}-{name}.svg"
        files.append((f, name))
        if only and name not in only:
            continue
        W, H, body, title = fn()
        open(os.path.join(OUT, f), "w").write(svg(W, H, body, title))
        print(f, round(W), H, os.path.getsize(os.path.join(OUT, f)))
    index(files)
    if not only or "holzstich-simple" in only:
        body, vb, title = holzstich_simple()
        f = os.path.join(OUT, "logo-06b-holzstich-simple.svg")
        open(f, "w").write(svg_vb(vb, body, title))
        print(os.path.basename(f), [round(v, 1) for v in vb], round(vb[2] / vb[3], 3), os.path.getsize(f))
