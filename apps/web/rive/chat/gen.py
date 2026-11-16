#!/usr/bin/env python3
"""Writes scene.rml for the "Así te contesta Sereno" piece: a phone with three conversations
(the contribution, what you really earned and the goal).
The page sets `question` (0, 1, 2; -1 = blank) and every text that holds a figure."""
import os

DEBUG = os.environ.get("DEBUG") == "1"
_n = [100]


def nid():
    _n[0] += 1
    return f"0:{_n[0]}"


NAVY, INK2, INK3 = "FF0F1430", "FF3A4170", "FF5A6190"
MIST, PERIWINKLE, WHITE = "FFEEF0F7", "FFDCE3FB", "FFFFFFFF"
AMBER, SKY, TEAL = "FFF7B538", "FF5BB8F0", "FF3FCFA6"
EXHALE = (0.16, 1, 0.3, 1)
INOUT = (0.45, 0, 0.55, 1)

AW, AH = 440, 860          # artboard
PX, PY = 30, 30            # phone frame
SX, SY = PX + 10, PY + 10  # screen
SW, SH = 360, 780
ids = {k: nid() for k in ["art", "artStyle", "sm", "font", "vm", "vmi", "p_question", "p_goalProgress", "cv_meter", "sym"]}
VM = ids["vm"]
STRS = {
    "income": "$4.800.000", "contribution": "$557.300", "health": "$240.000", "pension": "$307.200",
    "arl": "$10.100", "tax": "$300.000", "earned": "$3.942.700",
    "goalMonthly": "$300.000", "goalSaved": "$2.100.000", "goalTotal": "$8.000.000", "goalPercent": "26%",
    "goalDate": "julio de 2028",
}
for k in STRS:
    ids["p_" + k] = nid()


def path(prop):
    return f'{VM}-{ids["p_" + prop]}'


def style_el(sid, size, weight, color, tnum=True, spacing=0.0):
    sname = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}[weight]
    feat = '<TextStyleFeature tag="1953396077" featureValue="1" name="tnum"/>' if tnum else ""
    return (f'<TextStylePaint fontSize="{size}" letterSpacing="{spacing}" fontAssetId="{ids["font"]}" '
            f'familyName="Figtree" styleName="{sname}" name="S{weight}" id="{sid}">'
            f'<Fill name="Fill"><SolidColor colorValue="{color}" name="C"/></Fill>'
            f'<TextStyleAxis tag="2003265652" axisValue="{weight}" name="Weight"/>{feat}</TextStylePaint>')


def text(x, y, runs, size=15, weight=400, color=NAVY, width=None, origin_x=0.0, name="Text", line=None, align="left"):
    """runs: list of (text, prop or None, weight or None)."""
    styles, body = "", ""
    cache = {}
    for t, prop, w in runs:
        w = w or weight
        if w not in cache:
            cache[w] = nid()
            styles += style_el(cache[w], size, w, color)
        b = f'<DataBindContext sourcePathIds="{path(prop)}" propertyKey="268"/>' if prop else ""
        t = t if not prop else STRS[prop]
        body += f'<TextValueRun styleId="{cache[w]}" text="{t}" name="R">{b}</TextValueRun>'
    if line:
        styles = styles.replace('lineHeight', 'lineHeight')
        styles = styles.replace('<TextStylePaint ', f'<TextStylePaint lineHeight="{line}" ')
    sizing = f'sizingValue="autoHeight" width="{width}" wrapValue="wrap"' if width else 'sizingValue="autoWidth"'
    return f'<Text x="{x}" y="{y}" {sizing} alignValue="{align}" originX="{origin_x}" name="{name}">{styles}{body}</Text>'


def rect(x, y, w, h, color, r=0, name="R", stroke=None, sid=None, origin=(0, 0), feather=None):
    i = f' id="{sid}"' if sid else ""
    sh = ""
    if feather:
        c, st, oy = feather
        sh = f'<Fill fillRule="clockwise" name="Shadow"><SolidColor colorValue="{c}" name="C"/><Feather strength="{st}" offsetY="{oy}" name="F"/></Fill>'
    st = f'<Stroke thickness="1" name="S"><SolidColor colorValue="{stroke}" name="C"/></Stroke>' if stroke else ""
    return (f'<Shape x="{x}" y="{y}" name="{name}"{i}><Rectangle width="{w}" height="{h}" originX="{origin[0]}" originY="{origin[1]}" cornerRadiusTL="{r}" name="P"/>'
            f'{sh}<Fill name="F"><SolidColor colorValue="{color}" name="C"/></Fill>{st}</Shape>')


def node(x, y, inner, name="N", nid_=None, opacity=None):
    i = f' id="{nid_}"' if nid_ else ""
    o = f' opacity="{opacity}"' if opacity is not None else ""
    return f'<Node x="{x}" y="{y}" name="{name}"{i}{o}>{inner}</Node>'


def kf(value, frame, ease=None, kind="Double"):
    if ease is None:
        it = "hold" if kind == "Color" else "linear"
        return f'<KeyFrame{kind} value="{value}" frame="{frame}" interpolationType="{it}"/>'
    x1, y1, x2, y2 = ease
    return (f'<KeyFrame{kind} value="{value}" frame="{frame}" interpolationType="cubic">'
            f'<CubicEaseInterpolator x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"/></KeyFrame{kind}>')


def keyed(obj, prop_key, frames):
    return f'<KeyedObject objectId="{obj}"><KeyedProperty propertyKey="{prop_key}">{"".join(frames)}</KeyedProperty></KeyedObject>'


def enter(obj, start, dy=10, dx=0, dur=26):
    """Entrance: opacity 0→1 and offset to 0, on the exhale curve."""
    out = keyed(obj, 18, [kf(0, 0), kf(0, start, EXHALE), kf(1, start + dur)])
    if dy:
        out += keyed(obj, 14, [kf(BASE[obj][1] + dy, 0), kf(BASE[obj][1] + dy, start, EXHALE), kf(BASE[obj][1], start + dur)])
    if dx:
        out += keyed(obj, 13, [kf(BASE[obj][0] + dx, 0), kf(BASE[obj][0] + dx, start, EXHALE), kf(BASE[obj][0], start + dur)])
    return out


BASE = {}  # node id -> base (x, y), to animate absolute positions


def anode(x, y, inner, name):
    i = nid()
    BASE[i] = (x, y)
    return i, node(x, y, inner, name, i, opacity=0)


def checks(x, y, cid):
    return (f'<Shape x="{x}" y="{y}" name="Checks"><PointsPath isClosed="false" name="P">'
            f'<StraightVertex x="0" y="4"/><StraightVertex x="3" y="7"/><StraightVertex x="9" y="0"/></PointsPath>'
            f'<PointsPath isClosed="false" name="P2"><StraightVertex x="5" y="6"/><StraightVertex x="6" y="7"/><StraightVertex x="12" y="0"/></PointsPath>'
            f'<Stroke thickness="1.5" cap="round" join="round" name="S"><SolidColor colorValue="{INK3}" name="C" id="{cid}"/></Stroke></Shape>')


# ---------------- conversations ----------------
CONVS = []
anims_body = {}


def user_bubble(q, time, w):
    cid = nid()
    h = 54
    inner = (text(14, 9, [(q, None, None)], size=15)
             + text(w - 30, h - 20, [(time, None, None)], size=11, color=INK3, origin_x=1.0)
             + checks(w - 24, h - 17, cid)
             + rect(0, 0, w, h, PERIWINKLE, r=18, feather=("140F1430", 6, 2)))
    x = SW - 16 - w
    bid, xml = anode(x, 168, inner, "User bubble")
    return bid, xml, cid


def typing():
    dots = []
    inner = ""
    for i in range(3):
        d = nid()
        dots.append(d)
        inner += (f'<Shape x="{20 + i * 12}" y="20" name="Dot" id="{d}"><Ellipse width="7" height="7" name="P"/>'
                  f'<Fill name="F"><SolidColor colorValue="{INK3}" name="C"/></Fill></Shape>')
    inner += rect(0, 0, 64, 40, WHITE, r=18, feather=("140F1430", 6, 2))
    tid, xml = anode(16, 234, inner, "Typing")
    return tid, xml, dots


def replies(y, labels):
    xml, x = "", 16
    for lab in labels:
        w = round(len(lab) * 6.35 + 28)
        xml += node(x, 0, text(w / 2, 8, [(lab, None, None)], size=13, weight=500, origin_x=0.5)
                    + rect(0, 0, w, 34, "E6FFFFFF", r=17, stroke="330F1430"), "Reply")
        x += w + 8
    rid, out = anode(0, y, xml, "Replies")
    return rid, out


def build_conv(k):
    if k == 0:
        q, uw, time = "¿Cuánto es mi planilla este mes?", 268, "7:42"
    elif k == 1:
        q, uw, time = "¿Cuánto me gané de verdad este mes?", 292, "7:43"
    else:
        q, uw, time = "¿Cuánto llevo para la moto?", 236, "7:44"
    ub, ub_xml, chk = user_bubble(q, time, uw)
    ty, ty_xml, dots = typing()
    parts, body = [], ""
    AW_ = 298  # answer bubble width
    if k == 0:
        segs = []
        tot = 557300
        widths = [round(234 * v / tot) for v in (240000, 307200)]
        widths.append(max(6, 234 - widths[0] - widths[1] - 4))
        x = 0
        seg_xml = ""
        for w, c in zip(widths, (SKY, TEAL, AMBER)):
            s = nid()
            BASE[s] = (x, 0)
            seg_xml += (f'<Node x="{x}" y="0" scaleX="0" name="Seg" id="{s}">'
                        + rect(0, 0, w, 12, c, r=6) + '</Node>')
            segs.append(s)
            x += w + 2
        legend, rows = "", []
        for i, (lab, prop, c) in enumerate((("Salud", "health", SKY), ("Pensión", "pension", TEAL), ("ARL", "arl", AMBER))):
            r, rx = anode(0, 0 + i * 22, (f'<Shape x="5" y="9" name="D"><Ellipse width="8" height="8" name="P"/><Fill name="F"><SolidColor colorValue="{c}" name="C"/></Fill></Shape>'
                                         + text(16, 0, [(lab + " ", None, None), ("", prop, 600)], size=13, color=INK2)), "Legend row")
            legend += rx
            rows.append(r)
        card = (text(14, 12, [("", "contribution", None)], size=30, weight=700)
                + node(14, 56, seg_xml, "Stack")
                + node(14, 80, legend, "Legend")
                + text(14, 150, [("Base: 40% de ", None, None), ("", "income", None), (" · norma 2026", None, None)], size=11, color=INK3)
                + rect(0, 0, AW_ - 24, 172, "FFF4F6FC", r=14))
        inner = (text(14, 11, [("Con ", None, None), ("", "income", None), (" de honorarios, tu planilla de noviembre es:", None, None)], size=15, width=AW_ - 28)
                 + node(12, 58, card, "Card")
                 + text(AW_ - 14, 242, [(time, None, None)], size=11, color=INK3, origin_x=1.0)
                 + rect(0, 0, AW_, 262, WHITE, r=18, feather=("1A0F1430", 8, 3)))
        ab, ab_xml = anode(16, 234, inner, "Answer")
        rp, rp_xml = replies(234 + 262 + 10, ["¿De dónde sale?", "Recuérdame el próximo mes"])
        body = ub_xml + ty_xml + ab_xml + rp_xml
        A = enter(ub, 6, dy=0, dx=24) + typing_keys(ty, dots) + enter(ab, 104, dy=12) + ticks(chk)
        for i, s in enumerate(segs):
            A += keyed(s, 16, [kf(0, 0), kf(0, 128 + i * 12, EXHALE), kf(1, 160 + i * 12)])
        for i, r in enumerate(rows):
            A += enter(r, 140 + i * 8, dy=6)
        A += enter(rp, 196, dy=8)
        dur = 260
    elif k == 1:
        # what you really earned: what came in minus what is not yours
        cw = AW_ - 24
        rows_def = [("Entró", "", "income"), ("Planilla", "−", "contribution"), ("Para la DIAN", "−", "tax")]
        rows_xml, rows = "", []
        for i, (lab, sign, val) in enumerate(rows_def):
            r, rx = anode(0, 12 + i * 24, text(14, 0, [(lab, None, None)], size=13, color=INK2)
                          + text(cw - 14, 0, [(sign, None, 600), ("", val, 600)], size=13, origin_x=1.0), "Row")
            rows_xml += rx
            rows.append(r)
        ty_ = 12 + 3 * 24 + 8
        tot, tx = anode(0, ty_, rect(14, 0, cw - 28, 1, "260F1430") + text(14, 9, [("Te ganaste", None, None)], size=14, weight=700)
                        + text(cw - 14, 7, [("", "earned", 700)], size=17, origin_x=1.0), "Total")
        ch = ty_ + 40
        card = rows_xml + tx + rect(0, 0, cw, ch, "FFF4F6FC", r=14)
        inner = (text(14, 11, [("Esto es lo que te quedó de verdad en noviembre:", None, None)], size=15, width=AW_ - 28)
                 + node(12, 58, card, "Card")
                 + text(AW_ - 14, 58 + ch + 8, [(time, None, None)], size=11, color=INK3, origin_x=1.0)
                 + rect(0, 0, AW_, 58 + ch + 28, WHITE, r=18, feather=("1A0F1430", 8, 3)))
        ah = 58 + ch + 28
        ab, ab_xml = anode(16, 234, inner, "Answer")
        b2_inner = (text(14, 11, [("De ahí, ", None, None), ("", "goalMonthly", 600), (" van a tu moto.", None, None)], size=15)
                    + rect(0, 0, 252, 42, WHITE, r=18, feather=("1A0F1430", 8, 3)))
        b2, b2_xml = anode(16, 234 + ah + 8, b2_inner, "Answer 2")
        rp, rp_xml = replies(234 + ah + 8 + 42 + 10, ["¿Y el mes pasado?", "¿En qué se me fue?"])
        body = ub_xml + ty_xml + ab_xml + b2_xml + rp_xml
        A = enter(ub, 6, dy=0, dx=24) + typing_keys(ty, dots) + enter(ab, 104, dy=12) + ticks(chk)
        for i, r in enumerate(rows + [tot]):
            A += enter(r, 126 + i * 12, dy=6)
        A += enter(b2, 200, dy=10) + enter(rp, 232, dy=8)
        dur = 290
    else:
        # the goal: how much is saved, kept apart from spending
        fill = nid()
        meter = (f'<Node x="0" y="0" scaleX="0" name="Fill" id="{fill}">'
                 f'<Shape name="Bar"><Rectangle originX="0" originY="0" width="64" height="10" cornerRadiusTL="5" name="P">'
                 f'<DataBindContext sourcePathIds="{path("goalProgress")}" propertyKey="20" converterId="{ids["cv_meter"]}"/></Rectangle>'
                 f'<Fill name="F"><SolidColor colorValue="{TEAL}" name="C"/></Fill></Shape></Node>'
                 + rect(0, 0, 246, 10, "140F1430", r=5))
        card = (text(14, 12, [("Meta: moto", None, None)], size=13, weight=600, color=INK2)
                + text(AW_ - 24 - 14, 10, [("", "goalPercent", None)], size=16, weight=700, origin_x=1.0)
                + node(14, 40, meter, "Meter")
                + text(14, 60, [("Llevas ", None, None), ("", "goalSaved", 600), (" de ", None, None), ("", "goalTotal", None), (".", None, None)], size=12, color=INK2, width=AW_ - 24 - 28)
                + rect(0, 0, AW_ - 24, 86, "FFF4F6FC", r=14))
        inner = (text(14, 11, [("Vas bien. Este mes apartaste ", None, None), ("", "goalMonthly", 600), (" para la moto.", None, None)], size=15, width=AW_ - 28)
                 + node(12, 58, card, "Card")
                 + text(AW_ - 14, 156, [(time, None, None)], size=11, color=INK3, origin_x=1.0)
                 + rect(0, 0, AW_, 176, WHITE, r=18, feather=("1A0F1430", 8, 3)))
        ab, ab_xml = anode(16, 234, inner, "Answer")
        b2_inner = (text(14, 11, [("A este ritmo, la tienes en ", None, None), ("", "goalDate", None), (".", None, None)], size=15)
                    + rect(0, 0, 290, 42, WHITE, r=18, feather=("1A0F1430", 8, 3)))
        b2, b2_xml = anode(16, 234 + 176 + 8, b2_inner, "Answer 2")
        rp, rp_xml = replies(234 + 176 + 8 + 42 + 10, ["Apartar más", "Ver mis metas"])
        body = ub_xml + ty_xml + ab_xml + b2_xml + rp_xml
        A = enter(ub, 6, dy=0, dx=24) + typing_keys(ty, dots) + enter(ab, 104, dy=12) + ticks(chk)
        A += keyed(fill, 16, [kf(0, 0), kf(0, 130, EXHALE), kf(1, 190)])
        A += enter(b2, 200, dy=10) + enter(rp, 232, dy=8)
        dur = 290
    gid = nid()
    CONVS.append((gid, A, dur))
    # quick replies draw on top of everything; declaration order already does that
    return f'<Node x="0" y="0" name="Conv {k}" id="{gid}" opacity="0">{body}</Node>'


def typing_keys(ty, dots):
    out = keyed(ty, 18, [kf(0, 0), kf(0, 30, EXHALE), kf(1, 42), kf(1, 92, EXHALE), kf(0, 102)])
    out += keyed(ty, 14, [kf(BASE[ty][1] + 8, 0), kf(BASE[ty][1] + 8, 30, EXHALE), kf(BASE[ty][1], 42)])
    for i, d in enumerate(dots):
        fr = [kf(0.35, 0)]
        for c in range(3):
            base = 42 + c * 18 + i * 5
            fr += [kf(0.35, base, INOUT), kf(1, base + 8, INOUT), kf(0.35, base + 16)]
        out += keyed(d, 18, fr)
    return out


def ticks(cid):
    return keyed(cid, 37, [kf(INK3, 0, kind="Color"), kf(INK3, 96, kind="Color"), kf("FF4FA3E0", 98, kind="Color")])


convs_xml = build_conv(2) + build_conv(1) + build_conv(0)
CONVS.reverse()  # order 0, 1, 2

# ---------------- phone ----------------
def status_bar():
    return (text(28, 15, [("7:44", None, None)], size=15, weight=600)
            + f'<Shape x="{SW/2}" y="26" name="Island"><Rectangle width="104" height="30" cornerRadiusTL="15" name="P"/><Fill name="F"><SolidColor colorValue="FF05070F" name="C"/></Fill></Shape>'
            + "".join(rect(SW - 92 + i * 5, 26 - (2 + i * 2), 3, 4 + i * 2 + 2 - 2, NAVY, r=1, origin=(0, 0)) for i in range(4))
            + rect(SW - 64, 19, 24, 12, "00000000", r=4, stroke=NAVY) + rect(SW - 62, 21, 18, 8, NAVY, r=2) + rect(SW - 39, 23, 2, 4, NAVY, r=1))


def symbol(x, y, size):
    """The two-moon S as an image (4x PNG from the master brand SVG)."""
    return f'<Image x="{x}" y="{y}" scaleX="{size/104}" scaleY="{size/104}" assetId="{ids["sym"]}" name="Symbol"/>'


def header():
    return (f'<Shape x="18" y="86" name="Back"><PointsPath isClosed="false" name="P"><StraightVertex x="7" y="-8"/><StraightVertex x="0" y="0"/><StraightVertex x="7" y="8"/></PointsPath>'
            f'<Stroke thickness="2.2" cap="round" join="round" name="S"><SolidColor colorValue="{NAVY}" name="C"/></Stroke></Shape>'
            + f'<Node x="64" y="86" name="Avatar">' + symbol(0, 0, 26)
            + f'<Shape name="Disc"><Ellipse width="40" height="40" name="P"/><Fill name="F"><SolidColor colorValue="FF222A5A" name="C"/></Fill></Shape></Node>'
            + text(94, 66, [("Sereno", None, None)], size=17, weight=600)
            + text(94, 89, [("Ejemplo", None, None)], size=13, color=INK3)
            + rect(0, 118, SW, 1, "1A0F1430")
            + rect(0, 0, SW, 118, "F7FFFFFF"))


def composer():
    mic = (f'<Node x="{SW - 36}" y="{SH - 66}" name="Mic">'
           f'<Shape name="Body"><Rectangle width="8" height="13" cornerRadiusTL="4" y="-3" name="P"/>'
           f'<Stroke thickness="1.8" cap="round" name="S"><SolidColor colorValue="{NAVY}" name="C"/></Stroke></Shape>'
           f'<Shape name="Arc"><PointsPath isClosed="false" name="P"><StraightVertex x="-7" y="1"/><CubicMirroredVertex x="0" y="9" rotation="0" distance="5"/><StraightVertex x="7" y="1"/></PointsPath>'
           f'<Stroke thickness="1.8" cap="round" name="S"><SolidColor colorValue="{NAVY}" name="C"/></Stroke></Shape>'
           f'<Shape name="Circle"><Ellipse width="44" height="44" name="P"/><Fill name="F"><SolidColor colorValue="{AMBER}" name="C"/></Fill></Shape></Node>')
    return (mic + text(32, SH - 77, [("Escríbele a Sereno", None, None)], size=15, color=INK3)
            + rect(16, SH - 88, SW - 76, 44, WHITE, r=22, stroke="140F1430")
            + rect(SW / 2 - 60, SH - 14, 120, 5, "4D0F1430", r=3))


day = (text(SW / 2, 133, [("Hoy", None, None)], size=12, weight=500, color=INK2, origin_x=0.5)
       + rect(SW / 2 - 26, 128, 52, 24, "CCFFFFFF", r=12))

screen_clip = nid()
mask_id = nid()
screen = (f'<Node x="{SX}" y="{SY}" name="Screen">'
          + f'<ClippingShape sourceId="{mask_id}" name="Clip"/>'
          + f'<Shape name="Screen mask" id="{mask_id}"><Rectangle width="{SW}" height="{SH}" originX="0" originY="0" cornerRadiusTL="46" name="P"/></Shape>'
          + status_bar() + header() + composer() + convs_xml + day
          + f'<Shape name="Wallpaper" id="{screen_clip}"><Rectangle width="{SW}" height="{SH}" originX="0" originY="0" cornerRadiusTL="46" name="P"/>'
          f'<Fill name="F"><LinearGradient startX="0" startY="0" endX="0" endY="{SH}" name="G">'
          f'<GradientStop colorValue="FFF1F3FA" position="0"/><GradientStop colorValue="FFE6EAF7" position="1"/></LinearGradient></Fill></Shape>'
          + '</Node>')

frame = (f'<Shape x="{PX}" y="{PY}" name="Frame"><Rectangle width="{SW+20}" height="{SH+20}" originX="0" originY="0" cornerRadiusTL="56" name="P"/>'
         f'<Fill fillRule="clockwise" name="Shadow"><SolidColor colorValue="660F1430" name="C"/><Feather strength="34" offsetY="30" name="F"/></Fill>'
         f'<Fill name="Rim"><LinearGradient startX="0" startY="0" endX="{SW+20}" endY="{SH+20}" name="G">'
         f'<GradientStop colorValue="FF3A4060" position="0"/><GradientStop colorValue="FF141A30" position="0.45"/><GradientStop colorValue="FF2C3352" position="1"/></LinearGradient></Fill>'
         f'<Stroke thickness="1.5" name="Edge"><SolidColor colorValue="40FFFFFF" name="C"/></Stroke></Shape>')

# ---------------- animations and state machine ----------------
anims = ""
state_ids = [nid() for _ in range(4)]  # blank, c0, c1, c2
anim_ids = []
for k, (gid, A, dur) in enumerate(CONVS):
    vis = "".join(keyed(g, 18, [kf(1 if j == k else 0, 0)]) for j, (g, _, _) in enumerate(CONVS))
    aid = nid()
    anim_ids.append(aid)
    anims += f'<LinearAnimation loopValue="oneShot" duration="{dur}" name="Conv {k}" id="{aid}">{vis}{A}</LinearAnimation>'
blank_id = nid()
anims = (f'<LinearAnimation loopValue="oneShot" duration="1" name="Blank" id="{blank_id}">'
         + "".join(keyed(g, 18, [kf(0, 0)]) for g, _, _ in CONVS) + '</LinearAnimation>') + anims


def cond(val):
    return (f'<TransitionViewModelCondition><TransitionPropertyViewModelComparator><BindablePropertyNumber>'
            f'<DataBindContext sourcePathIds="{path("question")}" propertyKey="636"/></BindablePropertyNumber>'
            f'</TransitionPropertyViewModelComparator><TransitionValueNumberComparator value="{val}"/></TransitionViewModelCondition>')


states = ""
for si, (sid, aid, idx) in enumerate(zip(state_ids, [blank_id] + anim_ids, [-1, 0, 1, 2])):
    trans = "".join(f'<StateTransition stateToId="{state_ids[j]}" duration="0">{cond([-1,0,1,2][j])}</StateTransition>'
                    for j in range(4) if j != si)
    states += f'<AnimationState x="{200 + si * 200}" y="0" reset="true" animationId="{aid}" id="{sid}">{trans}</AnimationState>'
sm = (f'<StateMachine name="Chat" id="{ids["sm"]}"><StateMachineLayer name="Conversation" id="{nid()}">'
      f'<AnyState x="200" y="-160"/><ExitState x="400" y="-160"/>'
      f'<EntryState x="0" y="0"><StateTransition stateToId="{state_ids[1]}"/></EntryState>{states}</StateMachineLayer></StateMachine>')

vm = (f'<ViewModel defaultInstanceId="{ids["vmi"]}" name="ChatData" id="{VM}">'
      f'<ViewModelPropertyNumber name="question" id="{ids["p_question"]}"/><ViewModelPropertyNumber name="goalProgress" id="{ids["p_goalProgress"]}"/>'
      + "".join(f'<ViewModelPropertyString name="{k}" id="{ids["p_"+k]}"/>' for k in STRS)
      + f'<ViewModelInstance exports="true" name="Default" id="{ids["vmi"]}">'
      f'<ViewModelInstanceNumber propertyValue="{os.environ.get("QUESTION", "0")}" viewModelPropertyId="{ids["p_question"]}"/>'
      f'<ViewModelInstanceNumber propertyValue="0.2625" viewModelPropertyId="{ids["p_goalProgress"]}"/>'
      + "".join(f'<ViewModelInstanceString propertyValue="{v}" viewModelPropertyId="{ids["p_"+k]}"/>' for k, v in STRS.items())
      + '</ViewModelInstance></ViewModel>')

converters = f'<DataConverterRangeMapper minInput="0" maxInput="1" minOutput="0" maxOutput="246" clampLower="true" clampUpper="true" name="Meter" id="{ids["cv_meter"]}"/>'

debug_bg = (f'<Shape x="{AW/2}" y="{AH/2}" name="DEBUG bg"><Rectangle width="{AW}" height="{AH}" name="P"/>'
            f'<Fill name="F"><SolidColor colorValue="FFF6F7FB" name="C"/></Fill></Shape>') if DEBUG else ""

doc = (f'<Rive version="1" kind="fragment">'
       f'<Artboard defaultStateMachineId="{ids["sm"]}" viewModelId="{VM}" viewModelInstanceId="{ids["vmi"]}" styleId="{ids["artStyle"]}" '
       f'width="{AW}" height="{AH}" name="Chat" id="{ids["art"]}"><LayoutComponentStyle name="Artboard Style" id="{ids["artStyle"]}"/>'
       + sm + screen + frame + debug_bg + anims + '</Artboard>'
       + f'<FontAsset file="fonts/Figtree.ttf" name="Figtree" id="{ids["font"]}"/>'
       + f'<ImageAsset file="assets/s.png" name="symbol" id="{ids["sym"]}"/>' + vm + converters + '</Rive>')
open("scene.rml", "w").write(doc)
print("ok", _n[0])
