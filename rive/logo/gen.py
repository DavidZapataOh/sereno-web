#!/usr/bin/env python3
"""Genera scene.rml del logo animado: las dos lunas se juntan en la S y el farol respira.
Geometría exacta del SVG maestro (brand/logo/final/sereno-symbol.svg), arcos convertidos a Bézier."""
import math, os

DEBUG = os.environ.get("DEBUG") == "1"
_n = [100]


def nid():
    _n[0] += 1
    return f"0:{_n[0]}"


AMBER = "FFF7B538"
EXHALE = (0.16, 1, 0.3, 1)
INOUT = (0.45, 0, 0.55, 1)
AW, AH = 669, 256
ids = {k: nid() for k in ["art", "artStyle", "sm", "font", "vm", "vmi", "p_hover", "p_wordmark",
                          "sym", "moonA", "moonB", "halo", "word", "wordRange", "breath"]}
VM = ids["vm"]


# ---------- arcos SVG → cúbicas ----------
def arc_to_beziers(p0, p1, r, large, sweep):
    """Arco circular SVG (rx=ry=r, sin rotación) de p0 a p1 → lista de (c1, c2, p) absolutos."""
    (x1, y1), (x2, y2) = p0, p1
    dx, dy = (x1 - x2) / 2, (y1 - y2) / 2
    d2 = dx * dx + dy * dy
    r = max(r, math.sqrt(d2))
    sign = -1 if large == sweep else 1
    co = sign * math.sqrt(max(0, (r * r - d2) / d2))
    cx_, cy_ = co * dy, -co * dx
    cx, cy = cx_ + (x1 + x2) / 2, cy_ + (y1 + y2) / 2
    a1 = math.atan2((y1 - cy) / r, (x1 - cx) / r)
    a2 = math.atan2((y2 - cy) / r, (x2 - cx) / r)
    da = a2 - a1
    if sweep and da < 0:
        da += 2 * math.pi
    if not sweep and da > 0:
        da -= 2 * math.pi
    n = max(1, math.ceil(abs(da) / (math.pi / 2) - 1e-9))
    out = []
    step = da / n
    k = 4 / 3 * math.tan(step / 4)
    for i in range(n):
        t1, t2 = a1 + i * step, a1 + (i + 1) * step
        p_a = (cx + r * math.cos(t1), cy + r * math.sin(t1))
        p_b = (cx + r * math.cos(t2), cy + r * math.sin(t2))
        c1 = (p_a[0] - k * r * math.sin(t1), p_a[1] + k * r * math.cos(t1))
        c2 = (p_b[0] + k * r * math.sin(t2), p_b[1] - k * r * math.cos(t2))
        out.append((c1, c2, p_b))
    return out


def crescent(p0, p1, r_out, la1, sw1, r_in, la2, sw2):
    segs = arc_to_beziers(p0, p1, r_out, la1, sw1) + arc_to_beziers(p1, p0, r_in, la2, sw2)
    return p0, segs


def points_path(start, segs, ox, oy, pid=None):
    """Vértices CubicDetached: cada vértice lleva el handle de entrada (segmento anterior) y el de salida (siguiente)."""
    pts = [start] + [s[2] for s in segs[:-1]]
    n = len(segs)
    verts = ""
    for i, p in enumerate(pts):
        out_c = segs[i][0]
        in_c = segs[i - 1][1]
        def rd(c):
            vx, vy = c[0] - p[0], c[1] - p[1]
            return math.atan2(vy, vx), math.hypot(vx, vy)
        ir, idist = rd(in_c)
        orr, od = rd(out_c)
        verts += (f'<CubicDetachedVertex x="{p[0]-ox:.3f}" y="{p[1]-oy:.3f}" inRotation="{ir:.5f}" inDistance="{idist:.3f}" '
                  f'outRotation="{orr:.5f}" outDistance="{od:.3f}"/>')
    i = f' id="{pid}"' if pid else ""
    return f'<PointsPath isClosed="true" isClockwise="true" name="P"{i}>{verts}</PointsPath>'


# Lunas del SVG maestro (espacio 256x256)
A_start, A_segs = crescent((170.75, 41.52), (170.75, 130.12), 61.56, 1, 0, 45.6, 1, 1)
B_start, B_segs = crescent((85.25, 125.88), (85.25, 214.48), 61.56, 1, 1, 45.6, 1, 0)
# centros visuales de cada luna (para rotarlas sobre sí mismas)
CA, CB = (128.75, 85.82), (127.25, 170.18)

S = 200 / 256  # escala del símbolo en el lockup
SYM_X, SYM_Y = 20 + 128 * S, 28 + 128 * S  # centro del símbolo en el artboard


def moon(mid, start, segs, c, name):
    return (f'<Node x="{(c[0]-128)}" y="{(c[1]-128)}" name="{name}" id="{mid}">'
            f'<Shape name="Shape">{points_path(start, segs, c[0], c[1])}'
            f'<Fill name="F"><SolidColor colorValue="{AMBER}" name="C"/></Fill></Shape></Node>')


symbol = (f'<Node x="{SYM_X}" y="{SYM_Y}" scaleX="{S}" scaleY="{S}" name="Symbol" id="{ids["sym"]}">'
          + moon(ids["moonA"], A_start, A_segs, CA, "Moon top")
          + moon(ids["moonB"], B_start, B_segs, CB, "Moon bottom")
          + f'<Shape name="Halo" id="{ids["halo"]}" opacity="0.16" blendModeValue="screen"><Ellipse width="230" height="230" name="P"/>'
          f'<Fill fillRule="clockwise" name="F"><SolidColor colorValue="FFFFD27A" name="C"/><Feather strength="64" name="Fe"/></Fill></Shape>'
          + '</Node>')

# wordmark: Figtree 600, 150 px, tracking -1 %, línea base en y=165.5 (igual que make_final.py)
wsid = nid()
word = (f'<Text x="192" y="165.5" originValue="baseline" sizingValue="autoWidth" name="Wordmark" id="{ids["word"]}">'
        f'<TextStylePaint fontSize="150" letterSpacing="-1.5" fontAssetId="{ids["font"]}" familyName="Figtree" styleName="SemiBold" name="W" id="{wsid}">'
        f'<Fill name="F"><SolidColor colorValue="FFFFFFFF" name="C"><DataBindContext sourcePathIds="{VM}-{ids["p_wordmark"]}" propertyKey="37"/></SolidColor></Fill>'
        f'<TextStyleAxis tag="2003265652" axisValue="600" name="Weight"/></TextStylePaint>'
        f'<TextValueRun styleId="{wsid}" text="sereno" name="R"/>'
        f'<TextModifierGroup modifyOpacity="true" modifyTranslation="true" invertOpacity="true" opacity="0" y="22" name="Rise">'
        f'<TextModifierRange modifyFrom="1.2" modifyTo="1.6" falloffFrom="1.6" falloffTo="1.6" name="Sweep" id="{ids["wordRange"]}"/></TextModifierGroup></Text>')


def kf(v, f, ease=None, kind="Double"):
    if ease is None:
        return f'<KeyFrame{kind} value="{v}" frame="{f}" interpolationType="linear"/>'
    x1, y1, x2, y2 = ease
    return (f'<KeyFrame{kind} value="{v}" frame="{f}" interpolationType="cubic">'
            f'<CubicEaseInterpolator x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"/></KeyFrame{kind}>')


def keyed(obj, key, frames):
    return f'<KeyedObject objectId="{obj}"><KeyedProperty propertyKey="{key}">{"".join(frames)}</KeyedProperty></KeyedObject>'


# ---------- animaciones ----------
ax, ay = CA[0] - 128, CA[1] - 128
bx, by = CB[0] - 128, CB[1] - 128
intro = ""
# luna de arriba llega desde arriba-derecha girando; la de abajo desde abajo-izquierda
intro += keyed(ids["moonA"], 13, [kf(ax + 46, 0, EXHALE), kf(ax, 66)])
intro += keyed(ids["moonA"], 14, [kf(ay - 38, 0, EXHALE), kf(ay, 66)])
intro += keyed(ids["moonA"], 15, [kf(0.9, 0, EXHALE), kf(0, 66)])
intro += keyed(ids["moonA"], 18, [kf(0, 0, EXHALE), kf(1, 30)])
intro += keyed(ids["moonB"], 13, [kf(bx - 46, 0), kf(bx - 46, 6, EXHALE), kf(bx, 72)])
intro += keyed(ids["moonB"], 14, [kf(by + 38, 0), kf(by + 38, 6, EXHALE), kf(by, 72)])
intro += keyed(ids["moonB"], 15, [kf(0.9, 0), kf(0.9, 6, EXHALE), kf(0, 72)])
intro += keyed(ids["moonB"], 18, [kf(0, 0), kf(0, 6, EXHALE), kf(1, 36)])
# al encontrarse, un pulso del farol
intro += keyed(ids["halo"], 18, [kf(0, 0), kf(0, 52, EXHALE), kf(0.5, 76, INOUT), kf(0.16, 120)])
intro += keyed(ids["sym"], 16, [kf(S, 0), kf(S, 60, EXHALE), kf(S * 1.06, 74, INOUT), kf(S, 100)])
intro += keyed(ids["sym"], 17, [kf(S, 0), kf(S, 60, EXHALE), kf(S * 1.06, 74, INOUT), kf(S, 100)])
# las letras suben una a una
intro += (f'<KeyedObject objectId="{ids["wordRange"]}"><KeyedProperty propertyKey="327">{kf(-0.35, 0)}{kf(-0.35, 34, EXHALE)}{kf(1.2, 100)}</KeyedProperty>'
          f'<KeyedProperty propertyKey="336">{kf(1.6, 0)}</KeyedProperty>'
          f'<KeyedProperty propertyKey="317">{kf(0.0, 0)}{kf(0.0, 34, EXHALE)}{kf(1.6, 100)}</KeyedProperty>'
          f'<KeyedProperty propertyKey="318">{kf(1.6, 0)}</KeyedProperty></KeyedObject>')

breath = keyed(ids["halo"], 18, [kf(0.08, 0, INOUT), kf(0.26, 240)])
rest = keyed(ids["sym"], 15, [kf(0, 0)])
hover = keyed(ids["sym"], 15, [kf(-0.14, 0)])
hover_halo = keyed(ids["halo"], 16, [kf(1.18, 0)]) + keyed(ids["halo"], 17, [kf(1.18, 0)])
rest_halo = keyed(ids["halo"], 16, [kf(1, 0)]) + keyed(ids["halo"], 17, [kf(1, 0)])

A = {}


def anim(name, dur, loop, body):
    A[name] = nid()
    return f'<LinearAnimation loopValue="{loop}" duration="{dur}" name="{name}" id="{A[name]}">{body}</LinearAnimation>'


anims = (anim("Intro", 120, "oneShot", intro) + anim("Breath", 240, "pingPong", breath)
         + anim("Rest", 1, "oneShot", rest + rest_halo) + anim("Hover", 1, "oneShot", hover + hover_halo))


def cond(val):
    return (f'<TransitionViewModelCondition><TransitionPropertyViewModelComparator><BindablePropertyBoolean>'
            f'<DataBindContext sourcePathIds="{VM}-{ids["p_hover"]}" propertyKey="634"/></BindablePropertyBoolean>'
            f'</TransitionPropertyViewModelComparator><TransitionValueBooleanComparator value="{val}"/></TransitionViewModelCondition>')


ease_t = f'<CubicEaseInterpolator x1="{EXHALE[0]}" y1="{EXHALE[1]}" x2="{EXHALE[2]}" y2="{EXHALE[3]}"/>'
st_intro, st_breath, st_rest, st_hover = nid(), nid(), nid(), nid()
hit = nid()
sm = (f'<StateMachine name="Logo" id="{ids["sm"]}">'
      f'<StateMachineLayer name="Intro" id="{nid()}"><AnyState x="200" y="-120"/><ExitState x="400" y="-120"/>'
      f'<EntryState x="0" y="0"><StateTransition stateToId="{st_intro}"/></EntryState>'
      f'<AnimationState x="200" y="0" animationId="{A["Intro"]}" id="{st_intro}"/></StateMachineLayer>'
      f'<StateMachineLayer name="Breath" id="{nid()}"><AnyState x="200" y="-120"/><ExitState x="400" y="-120"/>'
      f'<EntryState x="0" y="0"><StateTransition stateToId="{st_breath}"/></EntryState>'
      f'<AnimationState x="200" y="0" animationId="{A["Breath"]}" id="{st_breath}"/></StateMachineLayer>'
      f'<StateMachineLayer name="Hover" id="{nid()}"><AnyState x="200" y="-120"/><ExitState x="400" y="-120"/>'
      f'<EntryState x="0" y="0"><StateTransition stateToId="{st_rest}"/></EntryState>'
      f'<AnimationState x="200" y="0" animationId="{A["Rest"]}" id="{st_rest}"><StateTransition stateToId="{st_hover}" duration="320" interpolationType="cubic">{ease_t}{cond("true")}</StateTransition></AnimationState>'
      f'<AnimationState x="400" y="0" animationId="{A["Hover"]}" id="{st_hover}"><StateTransition stateToId="{st_rest}" duration="420" interpolationType="cubic">{ease_t}{cond("false")}</StateTransition></AnimationState>'
      f'</StateMachineLayer>'
      + "".join(f'<StateMachineListenerSingle targetId="{hit}" listenerTypeValue="{t}" name="{t}" id="{nid()}"><ListenerViewModelChange>'
                f'<BindablePropertyBoolean propertyValue="{v}"><DataBindContext sourcePathIds="{VM}-{ids["p_hover"]}" propertyKey="634" direction="true"/>'
                f'</BindablePropertyBoolean></ListenerViewModelChange></StateMachineListenerSingle>' for t, v in (("enter", "true"), ("exit", "false")))
      + '</StateMachine>')

hit_area = (f'<Shape x="{AW/2}" y="{AH/2}" name="Hit" id="{hit}"><Rectangle width="{AW}" height="{AH}" name="P"/>'
            f'<Fill name="F"><SolidColor colorValue="00000000" name="C"/></Fill></Shape>')
bg = (f'<Shape x="{AW/2}" y="{AH/2}" name="DEBUG bg"><Rectangle width="{AW}" height="{AH}" name="P"/><Fill name="F"><SolidColor colorValue="FF2F5AA0" name="C"/></Fill></Shape>') if DEBUG else ""

vm = (f'<ViewModel defaultInstanceId="{ids["vmi"]}" name="LogoData" id="{VM}">'
      f'<ViewModelPropertyBoolean name="hover" id="{ids["p_hover"]}"/><ViewModelPropertyColor name="wordmark" id="{ids["p_wordmark"]}"/>'
      f'<ViewModelInstance exports="true" name="Default" id="{ids["vmi"]}">'
      f'<ViewModelInstanceBoolean propertyValue="false" viewModelPropertyId="{ids["p_hover"]}"/>'
      f'<ViewModelInstanceColor propertyValue="FFFFFFFF" viewModelPropertyId="{ids["p_wordmark"]}"/></ViewModelInstance></ViewModel>')

doc = (f'<Rive version="1" kind="fragment"><Artboard defaultStateMachineId="{ids["sm"]}" viewModelId="{VM}" viewModelInstanceId="{ids["vmi"]}" '
       f'styleId="{ids["artStyle"]}" width="{AW}" height="{AH}" name="Logo" id="{ids["art"]}"><LayoutComponentStyle name="Artboard Style" id="{ids["artStyle"]}"/>'
       + sm + hit_area + word + symbol + bg + anims + '</Artboard>'
       + f'<FontAsset file="fonts/Figtree.ttf" name="Figtree" id="{ids["font"]}"/>' + vm + '</Rive>')
open("scene.rml", "w").write(doc)
print("ok", _n[0], len(A_segs), len(B_segs))
