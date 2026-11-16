#!/usr/bin/env python3
"""Genera scene.rml del «reparto del pago»: una barra que se parte en tuya, planilla, DIAN y meta.
La página fija `progreso` (0-1) desde el scroll; un Joystick recorre la línea de tiempo con ese valor."""
import os

DEBUG = os.environ.get("DEBUG") == "1"
_n = [100]


def nid():
    _n[0] += 1
    return f"0:{_n[0]}"


NAVY, INK2, INK3 = "FF0F1430", "FF3A4170", "FF5A6190"
NEUTRAL = "FFCDD3EA"
EXHALE = (0.16, 1, 0.3, 1)
INOUT = (0.65, 0, 0.35, 1)
AW, AH = 1140, 470
CX, CY = 30, 20           # tarjeta
BX, BY, BW, BH = 52, 190, 976, 72
ids = {k: nid() for k in ["art", "artStyle", "sm", "font", "vm", "vmi", "p_progreso", "cv_map", "cv_ease", "cv_group",
                          "scrub", "dummy", "whole"]}
VM = ids["vm"]
STRS = {"total": "$4.800.000", "tuya": "$3.642.700", "planilla": "$557.300", "dian": "$300.000", "meta": "$300.000"}
for k in STRS:
    ids["p_" + k] = nid()


def path(p):
    return f'{VM}-{ids["p_" + p]}'


def style_el(sid, size, weight, color):
    sname = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}[weight]
    return (f'<TextStylePaint fontSize="{size}" fontAssetId="{ids["font"]}" familyName="Figtree" styleName="{sname}" '
            f'letterSpacing="{-1.6 if size > 50 else 0}" name="S" id="{sid}"><Fill name="F"><SolidColor colorValue="{color}" name="C"/></Fill>'
            f'<TextStyleAxis tag="2003265652" axisValue="{weight}" name="W"/><TextStyleFeature tag="1953396077" featureValue="1" name="tnum"/></TextStylePaint>')


def text(x, y, t, size, weight, color, bind=None, width=None, origin_x=0.0):
    sid = nid()
    b = f'<DataBindContext sourcePathIds="{path(bind)}" propertyKey="268"/>' if bind else ""
    t = STRS[bind] if bind else t
    sizing = f'sizingValue="autoHeight" width="{width}" wrapValue="wrap"' if width else 'sizingValue="autoWidth"'
    return (f'<Text x="{x}" y="{y}" {sizing} originX="{origin_x}" name="T">{style_el(sid, size, weight, color)}'
            f'<TextValueRun styleId="{sid}" text="{t}" name="R">{b}</TextValueRun></Text>')


def kf(v, f, ease=None, kind="Double"):
    if ease is None:
        return f'<KeyFrame{kind} value="{v}" frame="{f}" interpolationType="linear"/>'
    x1, y1, x2, y2 = ease
    return (f'<KeyFrame{kind} value="{v}" frame="{f}" interpolationType="cubic">'
            f'<CubicEaseInterpolator x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"/></KeyFrame{kind}>')


def keyed(obj, key, frames):
    return f'<KeyedObject objectId="{obj}"><KeyedProperty propertyKey="{key}">{"".join(frames)}</KeyedProperty></KeyedObject>'


# ---------- segmentos ----------
PARTS = [  # clave, etiqueta, nota, color final, fracción del pago
    ("tuya", "Tuya, para vivir", "Lo que de verdad puedes gastar", "FFE4E8F7", 0.7589),
    ("planilla", "Planilla", "Salud, pensión y ARL de este mes", "FF5BB8F0", 0.1161),
    ("dian", "Para la DIAN", "Lo que decides apartar para la renta", "FFE58BC0", 0.0625),
    ("meta", "Meta: moto", "Plata con nombre, que no se esfuma", "FFF7B538", 0.0625),
]
GAP = 10
start_w = [round(BW * f) for *_, f in PARTS]
start_w[0] = BW - sum(start_w[1:])
end_w = [round((BW - 3 * GAP) * f) for *_, f in PARTS]
end_w[0] = BW - 3 * GAP - sum(end_w[1:])
start_x, end_x, x0, x1 = [], [], BX, BX
for sw, ew in zip(start_w, end_w):
    start_x.append(x0); end_x.append(x1)
    x0 += sw; x1 += ew + GAP

segs, scrub = "", ""
for i, (k, *_rest) in enumerate(PARTS):
    color = PARTS[i][3]
    shp, rct, col = nid(), nid(), nid()
    stroke = f'<Stroke thickness="1" name="S"><SolidColor colorValue="1A0F1430" name="C"/></Stroke>' if k == "tuya" else ""
    segs += (f'<Shape x="{start_x[i]}" y="{BY}" name="Seg {k}" id="{shp}">'
             f'<Rectangle originX="0" originY="0" width="{start_w[i]}" height="{BH}" cornerRadiusTL="16" name="P" id="{rct}"/>'
             f'<Fill name="F"><SolidColor colorValue="{NEUTRAL}" name="C" id="{col}"/></Fill>{stroke}</Shape>')
    scrub += keyed(shp, 13, [kf(start_x[i], 0), kf(start_x[i], 14, INOUT), kf(end_x[i], 58)])
    scrub += keyed(rct, 20, [kf(start_w[i], 0), kf(start_w[i], 14, INOUT), kf(end_w[i], 58)])
    scrub += keyed(col, 37, [kf(NEUTRAL, 0, kind="Color"), kf(NEUTRAL, 22 + i * 5, kind="Color"), kf(color, 50 + i * 5, kind="Color")])

whole = (f'<Shape x="{BX}" y="{BY}" name="Whole" id="{ids["whole"]}"><Rectangle originX="0" originY="0" width="{BW}" height="{BH}" cornerRadiusTL="18" name="P"/>'
         f'<Fill name="F"><SolidColor colorValue="{NEUTRAL}" name="C"/></Fill></Shape>')
scrub += keyed(ids["whole"], 18, [kf(1, 0), kf(1, 12, INOUT), kf(0, 30)])

# ---------- leyendas ----------
LX = [BX, BX + 400, BX + 600, BX + 800]
legend = ""
for i, (k, lab, note, color, _f) in enumerate(PARTS):
    lid = nid()
    dot_stroke = f'<Stroke thickness="1" name="S"><SolidColor colorValue="330F1430" name="C"/></Stroke>' if k == "tuya" else ""
    inner = (f'<Shape x="5" y="11" name="Dot"><Ellipse width="11" height="11" name="P"/><Fill name="F"><SolidColor colorValue="{color}" name="C"/></Fill>{dot_stroke}</Shape>'
             + text(20, 0, lab, 16, 500, INK2)
             + text(20, 26, "", 27, 700, NAVY, bind=k)
             + text(20, 64, note, 14, 400, INK3, width=160 if k != "tuya" else 300))
    legend += f'<Node x="{LX[i]}" y="292" opacity="0" name="Legend {k}" id="{lid}">{inner}</Node>'
    s = 62 + i * 8
    scrub += keyed(lid, 18, [kf(0, 0), kf(0, s, EXHALE), kf(1, s + 14)])
    scrub += keyed(lid, 14, [kf(306, 0), kf(306, s, EXHALE), kf(292, s + 14)])

# ---------- tarjeta ----------
chip = (f'<Node x="{BX + BW - 84}" y="44" name="Chip">' + text(42, 7, "Ejemplo", 13, 500, INK2, origin_x=0.5)
        + f'<Shape x="42" y="15" name="Bg"><Rectangle width="84" height="30" cornerRadiusTL="15" name="P"/>'
        f'<Fill name="F"><SolidColor colorValue="FFF6F7FB" name="C"/></Fill><Stroke thickness="1" name="S"><SolidColor colorValue="170F1430" name="C"/></Stroke></Shape></Node>')
card = (f'<Node x="{CX}" y="{CY}" name="Card">'
        + text(BX, 44, "Te pagaron", 18, 500, INK2) + chip
        + text(BX, 72, "", 76, 700, NAVY, bind="total")
        + legend + whole + segs
        + f'<Shape x="{1080/2}" y="{420/2}" name="Bg"><Rectangle width="1080" height="420" cornerRadiusTL="32" name="P"/>'
        f'<Fill fillRule="clockwise" name="Shadow"><SolidColor colorValue="380F1430" name="C"/><Feather strength="30" offsetY="18" name="F"/></Fill>'
        f'<Fill name="F"><SolidColor colorValue="F2FFFFFF" name="C"/></Fill><Stroke thickness="1" name="S"><SolidColor colorValue="E6FFFFFF" name="C"/></Stroke></Shape>'
        + '</Node>')

joystick = (f'<Joystick posX="0" posY="0" width="10" height="10" x="1" xId="{ids["scrub"]}" yId="{ids["dummy"]}" name="Scroll" id="{nid()}">'
            f'<DataBindContext sourcePathIds="{path("progreso")}" propertyKey="299" converterId="{ids["cv_group"]}"/></Joystick>')

idle = nid()
sm = (f'<StateMachine name="Split" id="{ids["sm"]}"><StateMachineLayer name="L" id="{nid()}"><AnyState x="200" y="-120"/><ExitState x="400" y="-120"/>'
      f'<EntryState x="0" y="0"><StateTransition stateToId="{idle}"/></EntryState><AnimationState x="200" y="0" animationId="{ids["dummy"]}" id="{idle}"/>'
      f'</StateMachineLayer></StateMachine>')

anims = (f'<LinearAnimation loopValue="oneShot" duration="100" name="Scrub" id="{ids["scrub"]}">{scrub}</LinearAnimation>'
         f'<LinearAnimation loopValue="oneShot" duration="1" name="Idle" id="{ids["dummy"]}"/>')

vm = (f'<ViewModel defaultInstanceId="{ids["vmi"]}" name="SplitData" id="{VM}"><ViewModelPropertyNumber name="progreso" id="{ids["p_progreso"]}"/>'
      + "".join(f'<ViewModelPropertyString name="{k}" id="{ids["p_"+k]}"/>' for k in STRS)
      + f'<ViewModelInstance exports="true" name="Default" id="{ids["vmi"]}">'
      f'<ViewModelInstanceNumber propertyValue="{os.environ.get("P", "1")}" viewModelPropertyId="{ids["p_progreso"]}"/>'
      + "".join(f'<ViewModelInstanceString propertyValue="{v}" viewModelPropertyId="{ids["p_"+k]}"/>' for k, v in STRS.items())
      + '</ViewModelInstance></ViewModel>')

converters = (f'<DataConverterRangeMapper minInput="0" maxInput="1" minOutput="-1" maxOutput="1" clampLower="true" clampUpper="true" name="To joystick" id="{ids["cv_map"]}"/>'
              f'<DataConverterInterpolator interpolationType="cubic" duration="0.35" name="Smooth" id="{ids["cv_ease"]}">'
              f'<CubicEaseInterpolator x1="0.25" y1="0.1" x2="0.25" y2="1"/></DataConverterInterpolator>'
              f'<DataConverterGroup name="Scroll" id="{ids["cv_group"]}"><DataConverterGroupItem converterId="{ids["cv_map"]}"/>'
              f'<DataConverterGroupItem converterId="{ids["cv_ease"]}"/></DataConverterGroup>')

bg = (f'<Shape x="{AW/2}" y="{AH/2}" name="DEBUG bg"><Rectangle width="{AW}" height="{AH}" name="P"/><Fill name="F"><SolidColor colorValue="FFE4E8F7" name="C"/></Fill></Shape>') if DEBUG else ""

doc = (f'<Rive version="1" kind="fragment"><Artboard defaultStateMachineId="{ids["sm"]}" viewModelId="{VM}" viewModelInstanceId="{ids["vmi"]}" '
       f'styleId="{ids["artStyle"]}" width="{AW}" height="{AH}" name="Split" id="{ids["art"]}"><LayoutComponentStyle name="Artboard Style" id="{ids["artStyle"]}"/>'
       + sm + card + bg + joystick + anims + '</Artboard>'
       + f'<FontAsset file="fonts/Figtree.ttf" name="Figtree" id="{ids["font"]}"/>' + vm + converters + '</Rive>')
open("scene.rml", "w").write(doc)
print("ok", _n[0], end_w, end_x)
