#!/usr/bin/env python3
"""Writes scene.rml for the Sereno hero (cards in orbit) for the Rive CLI.
Measurements come from the approved preview (.impeccable/mocks/decision2/a2.png),
card box in the comp: origin (770,110), 640x570. OX/OY leave room for the shadows."""

import os
DEBUG = os.environ.get("DEBUG") == "1"
OX, OY = 24, 24
W, H = 640 + OX * 2 + 24, 570 + OY * 2 + 12

_n = [100]


def nid():
    _n[0] += 1
    return f"0:{_n[0]}"


NAVY, INK2 = "FF0F1430", "FF3A4170"
CARD, BORDER = "DBF0F3FD", "C7FFFFFF"
AMBER, TEAL_A, TEAL_B = "FFF7B538", "FF36C79C", "FF3FCFA6"
EXHALE = (0.16, 1, 0.3, 1)
INOUT = (0.45, 0, 0.55, 1)

ids = {k: nid() for k in [
    "art", "artStyle", "sm", "font", "vm", "vmi",
    "p_contribution", "p_breakdown", "p_progress", "p_progressText", "p_remaining", "p_source",
    "p_h1", "p_h2", "p_h3",
    "cv_map", "cv_ease", "cv_group",
        "orbitNode", "orbitShape", "orbitTrim", "dotNode",
]}
VM = ids["vm"]


def path(prop):
    return f'{VM}-{ids["p_" + prop]}'


def kf(value, frame, ease=None, kind="Double"):
    if ease is None:
        return f'<KeyFrame{kind} value="{value}" frame="{frame}" interpolationType="linear"/>'
    x1, y1, x2, y2 = ease
    return (f'<KeyFrame{kind} value="{value}" frame="{frame}" interpolationType="cubic">'
            f'<CubicEaseInterpolator x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"/></KeyFrame{kind}>')


def keyed(obj, prop_key, frames):
    inner = "".join(frames)
    return f'<KeyedObject objectId="{obj}"><KeyedProperty propertyKey="{prop_key}">{inner}</KeyedProperty></KeyedObject>'


STYLES = {
    "st_title": (24, 600, "FF0F1430", True, 0.0),
    "st_title_sm": (21, 600, "FF0F1430", True, 0.0),
    "st_amount": (54, 700, "FF0F1430", True, -1.3),
    "st_body": (16.5, 400, "FF3A4170", True, 0.0),
    "st_body_lg": (22, 400, "FF3A4170", True, 0.0),
    "st_pct": (22, 700, "FF0F1430", True, 0.0),
    "st_chip": (14, 500, "FF3A4170", False, 0.0),
}


def text(x, y, st, run_text, bind=None, name="Text", origin_x=0.0, tid=None, modifier=""):
    sid = nid()
    size, weight, color, tnum, spacing = STYLES[st]
    b = f'<DataBindContext sourcePathIds="{path(bind)}" propertyKey="268"/>' if bind else ""
    i = f' id="{tid}"' if tid else ""
    return (f'<Text x="{x}" y="{y}" sizingValue="autoWidth" originX="{origin_x}" name="{name}"{i}>'
            + style_el(sid, size, weight, color, tnum, spacing)
            + f'<TextValueRun styleId="{sid}" text="{run_text}" name="Run">{b}</TextValueRun>{modifier}</Text>')


def style_el(sid, size, weight, color, tnum=True, spacing=0.0):
    sname = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}[weight]
    feat = '<TextStyleFeature tag="1953396077" featureValue="1" name="tnum"/>' if tnum else ""
    return (f'<TextStylePaint fontSize="{size}" letterSpacing="{spacing}" fontAssetId="{ids["font"]}" '
            f'familyName="Figtree" styleName="{sname}" name="S{weight}" id="{sid}">'
            f'<Fill name="Fill"><SolidColor colorValue="{color}" name="C"/></Fill>'
            f'<TextStyleAxis tag="2003265652" axisValue="{weight}" name="Weight"/>{feat}</TextStylePaint>')


def card_bg(w, h, sid, r=22):
    """Card: soft navy shadow + translucent body + white border."""
    return (f'<Shape name="Card" id="{sid}">'
            f'<Rectangle width="{w}" height="{h}" cornerRadiusTL="{r}" name="Path"/>'
            f'<Fill fillRule="clockwise" name="Shadow"><SolidColor colorValue="4D0F1430" name="C"/>'
            f'<Feather strength="26" offsetY="22" name="F"/></Fill>'
            f'<Fill fillRule="clockwise" name="Contact"><SolidColor colorValue="140F1430" name="C"/>'
            f'<Feather strength="3" offsetY="2" name="F"/></Fill>'
            f'<Fill name="Body"><SolidColor colorValue="{CARD}" name="C"/></Fill>'
            f'<Stroke thickness="1" name="Border"><SolidColor colorValue="{BORDER}" name="C"/></Stroke>'
            f'</Shape>')


def chip(x_right, y):
    w, h = 84, 30
    x = x_right - w
    return (f'<Node x="{x}" y="{y}" name="Chip">'
            + text(w / 2, 7.5, "st_chip", "Ejemplo", name="ChipText", origin_x=0.5)
            + f'<Shape x="{w/2}" y="{h/2}" name="ChipBg"><Rectangle width="{w}" height="{h}" cornerRadiusTL="15" name="Path"/>'
            f'<Fill name="F"><SolidColor colorValue="C7FFFFFF" name="C"/></Fill>'
            f'<Stroke thickness="1" name="S"><SolidColor colorValue="170F1430" name="C"/></Stroke></Shape>'
            f'</Node>')


# ---------- cards ----------
CARDS = [
    # (key, x, y, w, h)
    ("c1", 5, 60, 450, 198),
    ("c2", 100, 263, 508, 158),
    ("c3", 233, 445, 399, 96),
]
for k, *_ in CARDS:
    for part in ("float", "hover", "intro", "bg"):
        ids[f"{k}_{part}"] = nid()
ids["meterNode"] = nid()
ids["amtRange"] = nid()
ids["barShape"] = nid()
ids["shine"] = nid()
ids["meterRect"] = nid()


def card_content(k, w, h):
    if k == "c1":
        return (text(28, 24, "st_title", "Planilla de noviembre", name="Title")
                + chip(w - 26, 22)
                + text(28, 60, "st_amount", "$557.300", bind="contribution", name="Amount", modifier=(f'<TextModifierGroup modifyOpacity="true" modifyTranslation="true" invertOpacity="true" opacity="0" y="26" name="Rise">'
                  f'<TextModifierRange modifyFrom="1.2" modifyTo="1.4" falloffFrom="1.4" falloffTo="1.4" name="Sweep" id="{ids["amtRange"]}"/></TextModifierGroup>'))
                + f'<Shape x="{w/2}" y="138" name="Divider"><Rectangle width="{w-56}" height="1" name="Path"/>'
                f'<Fill name="F"><SolidColor colorValue="1F0F1430" name="C"/></Fill></Shape>'
                + text(28, 152, "st_body", "Salud $240.000 · Pensión $307.200 · ARL $10.100", bind="breakdown", name="Breakdown"))
    if k == "c2":
        track_w = 386
        return (text(28, 22, "st_title", "Tope DIAN 2026", name="Title")
                + chip(w - 26, 20)
                + f'<Node x="28" y="70" name="Meter">'
                f'<Node name="Fill wrap" id="{ids["meterNode"]}">'
                f'<Shape name="Shine" id="{ids["shine"]}" x="-80"><Rectangle originX="0" originY="0" width="70" height="24" name="P"/>'
                f'<Fill name="F"><LinearGradient startX="0" startY="0" endX="70" endY="0" name="G">'
                f'<GradientStop colorValue="00FFFFFF" position="0"/><GradientStop colorValue="8CFFFFFF" position="0.5"/><GradientStop colorValue="00FFFFFF" position="1"/>'
                f'</LinearGradient></Fill><ClippingShape sourceId="{ids["barShape"]}" name="Clip"/></Shape>'
                f'<Shape name="Bar" id="{ids["barShape"]}"><Rectangle originX="0" originY="0" width="303" height="24" cornerRadiusTL="12" name="Path" id="{ids["meterRect"]}">'
                f'<DataBindContext sourcePathIds="{path("progress")}" propertyKey="20" converterId="{ids["cv_group"]}"/></Rectangle>'
                f'<Fill name="F"><LinearGradient startX="0" startY="0" endX="{track_w}" endY="0" name="G">'
                f'<GradientStop colorValue="{TEAL_A}" position="0"/><GradientStop colorValue="{TEAL_B}" position="1"/>'
                f'</LinearGradient></Fill></Shape></Node>'
                f'<Shape name="Track"><Rectangle originX="0" originY="0" width="{track_w}" height="24" cornerRadiusTL="12" name="Path"/>'
                f'<Fill name="F"><SolidColor colorValue="140F1430" name="C"/></Fill></Shape>'
                f'</Node>'
                + text(w - 28, 68, "st_pct", "79%", bind="progressText", name="Pct", origin_x=1.0)
                + text(28, 106, "st_body_lg", "Te faltan $15.723.600", bind="remaining", name="Remaining"))
    return (text(28, 20, "st_title_sm", "Cada cifra, con su fuente", name="Title")
            + chip(w - 26, 17)
            + text(28, 54, "st_body_lg", "UVT 2026 = $52.374", bind="source", name="Source"))


cards_xml = ""
for k, x, y, w, h in reversed(CARDS):  # declared first, so the last card draws on top
    cards_xml += (
        f'<Node x="{OX + x}" y="{OY + y}" name="{k} float" id="{ids[k+"_float"]}">'
        f'<Node x="{w/2}" y="{h/2}" name="{k} hover" id="{ids[k+"_hover"]}">'
        f'<Node name="{k} intro" id="{ids[k+"_intro"]}">'
        f'<Node x="{-w/2}" y="{-h/2}" name="{k} content">'
        + card_content(k, w, h)
        + f'<Node x="{w/2}" y="{h/2}" name="bgpos">{card_bg(w, h, ids[k+"_bg"])}</Node>'
        + '</Node></Node></Node></Node>')

# ---------- orbit ----------
ORX, ORY, OCX, OCY = 248, 283, 272, 285
orbit_xml = (
    f'<Node x="{OX + OCX}" y="{OY + OCY}" name="Orbit" id="{ids["orbitNode"]}">'
    f'<Node name="Dot" id="{ids["dotNode"]}">'
    f'<FollowPathConstraint targetId="{ids["orbitShape"]}" distance="0.12" orient="false" name="Follow" id="{nid()}"/>'
    f'<Shape name="DotShape"><Ellipse width="11" height="11" name="P"/>'
    f'<Fill fillRule="clockwise" name="Glow"><SolidColor colorValue="CCF7B538" name="C"/><Feather strength="12" name="F"/></Fill>'
    f'<Fill name="Core"><SolidColor colorValue="{AMBER}" name="C"/></Fill></Shape>'
    f'</Node>'
    f'<Shape name="Ring" id="{ids["orbitShape"]}"><Ellipse width="{ORX*2}" height="{ORY*2}" name="P"/>'
    f'<Stroke thickness="1.6" cap="round" name="S"><SolidColor colorValue="D9FFFFFF" name="C"/>'
    f'<TrimPath start="0" end="1" modeValue="sequential" name="Trim" id="{ids["orbitTrim"]}"/>'
    f'<DashPath name="Dashes"><Dash length="5" name="On"/><Dash length="7" name="Off"/></DashPath>'
    f'</Stroke></Shape>'
    f'</Node>')

# ---------- animations ----------
anims = {}


def anim(name, dur, loop, body):
    aid = nid()
    anims[name] = aid
    return f'<LinearAnimation loopValue="{loop}" duration="{dur}" name="{name}" id="{aid}">{body}</LinearAnimation>'


intro_body = keyed(ids["orbitTrim"], 115, [kf(0, 0), kf(0, 10, EXHALE), kf(1, 110)])
intro_body += keyed(ids["orbitNode"], 18, [kf(0, 0, EXHALE), kf(1, 40)])
for i, (k, x, y, w, h) in enumerate(CARDS):
    s = 13 + i * 6
    e = s + 54
    intro_body += keyed(ids[k + "_intro"], 18, [kf(0, 0), kf(0, s, EXHALE), kf(1, e)])
    intro_body += keyed(ids[k + "_intro"], 14, [kf(14, 0), kf(14, s, EXHALE), kf(0, e)])
intro_body += keyed(ids["meterNode"], 16, [kf(0, 0), kf(0, 40, EXHALE), kf(1, 100)])
intro_body += (f'<KeyedObject objectId="{ids["amtRange"]}">'
               f'<KeyedProperty propertyKey="327">{kf(-0.3, 0)}{kf(-0.3, 22, EXHALE)}{kf(1.2, 82)}</KeyedProperty>'
               f'<KeyedProperty propertyKey="336">{kf(1.4, 0)}</KeyedProperty>'
               f'<KeyedProperty propertyKey="317">{kf(0.0, 0)}{kf(0.0, 22, EXHALE)}{kf(1.4, 82)}</KeyedProperty>'
               f'<KeyedProperty propertyKey="318">{kf(1.4, 0)}</KeyedProperty></KeyedObject>')
intro_body += keyed(ids["shine"], 13, [kf(-80, 0), kf(-80, 96, (0.4, 0, 0.2, 1)), kf(420, 150)])
intro = anim("Intro", 150, "oneShot", intro_body)

floats = ""
for (k, x, y, w, h), (amp, dur) in zip(CARDS, [(-5, 420), (-4, 480), (-6, 540)]):
    floats += anim(f"Float {k}", dur, "pingPong", keyed(ids[k + "_float"], 14, [kf(OY + y, 0, INOUT), kf(OY + y + amp, dur)]))
orbit_loop = anim("Orbit dot", 1080, "loop", keyed(ids["dotNode"], 363, [kf(0.12, 0), kf(1.12, 1080)]))

hover_anims = ""
for k, x, y, w, h in CARDS:
    hover_anims += anim(f"{k} rest", 1, "oneShot", keyed(ids[k + "_hover"], 14, [kf(h / 2, 0)]) + keyed(ids[k + "_hover"], 16, [kf(1, 0)]) + keyed(ids[k + "_hover"], 17, [kf(1, 0)]))
    hover_anims += anim(f"{k} lift", 1, "oneShot", keyed(ids[k + "_hover"], 14, [kf(h / 2 - 7, 0)]) + keyed(ids[k + "_hover"], 16, [kf(1.015, 0)]) + keyed(ids[k + "_hover"], 17, [kf(1.015, 0)]))

# ---------- state machine ----------
def layer(name, entry_anim, extra_states="", entry_id=None):
    sid = entry_id or nid()
    return (f'<StateMachineLayer name="{name}" id="{nid()}"><AnyState x="400" y="-120"/><ExitState x="600" y="-120"/>'
            f'<EntryState x="0" y="0"><StateTransition stateToId="{sid}"/></EntryState>'
            f'<AnimationState x="200" y="0" animationId="{anims[entry_anim]}" id="{sid}"/>{extra_states}</StateMachineLayer>')


def hover_layer(k, idx):
    rest_id, lift_id = nid(), nid()
    prop = f"h{idx}"
    cond = lambda val: (f'<TransitionViewModelCondition><TransitionPropertyViewModelComparator><BindablePropertyBoolean>'
                        f'<DataBindContext sourcePathIds="{path(prop)}" propertyKey="634"/></BindablePropertyBoolean>'
                        f'</TransitionPropertyViewModelComparator><TransitionValueBooleanComparator value="{val}"/></TransitionViewModelCondition>')
    ease = f'<CubicEaseInterpolator x1="{EXHALE[0]}" y1="{EXHALE[1]}" x2="{EXHALE[2]}" y2="{EXHALE[3]}"/>'
    return (f'<StateMachineLayer name="Hover {k}" id="{nid()}"><AnyState x="400" y="-120"/><ExitState x="600" y="-120"/>'
            f'<EntryState x="0" y="0"><StateTransition stateToId="{rest_id}"/></EntryState>'
            f'<AnimationState x="200" y="0" animationId="{anims[k+" rest"]}" id="{rest_id}">'
            f'<StateTransition stateToId="{lift_id}" duration="260" interpolationType="cubic">{ease}{cond("true")}</StateTransition></AnimationState>'
            f'<AnimationState x="400" y="0" animationId="{anims[k+" lift"]}" id="{lift_id}">'
            f'<StateTransition stateToId="{rest_id}" duration="320" interpolationType="cubic">{ease}{cond("false")}</StateTransition></AnimationState>'
            f'</StateMachineLayer>')


def listeners():
    out = ""
    for i, (k, *_) in enumerate(CARDS, 1):
        for typ, val in (("enter", "true"), ("exit", "false")):
            out += (f'<StateMachineListenerSingle targetId="{ids[k+"_bg"]}" listenerTypeValue="{typ}" name="{k} {typ}" id="{nid()}">'
                    f'<ListenerViewModelChange><BindablePropertyBoolean propertyValue="{val}">'
                    f'<DataBindContext sourcePathIds="{path(f"h{i}")}" propertyKey="634" direction="true"/>'
                    f'</BindablePropertyBoolean></ListenerViewModelChange></StateMachineListenerSingle>')
    return out


sm = (f'<StateMachine name="Hero" id="{ids["sm"]}">'
      + layer("Intro", "Intro")
      + "".join(layer(f"Float {k}", f"Float {k}") for k, *_ in CARDS)
      + layer("Orbit", "Orbit dot")
      + "".join(hover_layer(k, i) for i, (k, *_) in enumerate(CARDS, 1))
      + listeners()
      + '</StateMachine>')

vm = (f'<ViewModel defaultInstanceId="{ids["vmi"]}" name="HeroData" id="{VM}">'
      + "".join(f'<ViewModelPropertyString name="{p}" id="{ids["p_"+p]}"/>' for p in ["contribution", "breakdown", "progressText", "remaining", "source"])
      + f'<ViewModelPropertyNumber name="progress" id="{ids["p_progress"]}"/>'
      + "".join(f'<ViewModelPropertyBoolean name="h{i}" id="{ids[f"p_h{i}"]}"/>' for i in (1, 2, 3))
      + f'<ViewModelInstance exports="true" name="Default" id="{ids["vmi"]}">'
      + "".join(f'<ViewModelInstanceString propertyValue="{v}" viewModelPropertyId="{ids["p_"+p]}"/>' for p, v in [
          ("contribution", "$557.300"), ("breakdown", "Salud $240.000 · Pensión $307.200 · ARL $10.100"),
          ("progressText", "79%"), ("remaining", "Te faltan $15.723.600"), ("source", "UVT 2026 = $52.374")])
      + f'<ViewModelInstanceNumber propertyValue="0.786" viewModelPropertyId="{ids["p_progress"]}"/>'
      + "".join(f'<ViewModelInstanceBoolean propertyValue="false" viewModelPropertyId="{ids[f"p_h{i}"]}"/>' for i in (1, 2, 3))
      + '</ViewModelInstance></ViewModel>')

converters = (f'<DataConverterRangeMapper minInput="0" maxInput="1" minOutput="0" maxOutput="386" clampLower="true" clampUpper="true" name="ToWidth" id="{ids["cv_map"]}"/>'
              f'<DataConverterInterpolator interpolationType="cubic" duration="0.7" name="Ease" id="{ids["cv_ease"]}">'
              f'<CubicEaseInterpolator x1="{EXHALE[0]}" y1="{EXHALE[1]}" x2="{EXHALE[2]}" y2="{EXHALE[3]}"/></DataConverterInterpolator>'
              f'<DataConverterGroup name="Width" id="{ids["cv_group"]}"><DataConverterGroupItem converterId="{ids["cv_map"]}"/>'
              f'<DataConverterGroupItem converterId="{ids["cv_ease"]}"/></DataConverterGroup>')

doc = (f'<Rive version="1" kind="fragment">'
       f'<Artboard defaultStateMachineId="{ids["sm"]}" viewModelId="{VM}" viewModelInstanceId="{ids["vmi"]}" styleId="{ids["artStyle"]}" '
       f'width="{W}" height="{H}" name="Hero" id="{ids["art"]}">'
       f'<LayoutComponentStyle name="Artboard Style" id="{ids["artStyle"]}"/>'
       + sm + cards_xml + orbit_xml
       + (f'<Image x="{W/2}" y="{H/2}" assetId="0:99" name="DEBUG sky"/>' if DEBUG else "")
       + intro + floats + orbit_loop + hover_anims
       + '</Artboard>'
       + f'<FontAsset file="fonts/Figtree.ttf" name="Figtree" id="{ids["font"]}"/>'
       + (f'<ImageAsset file="debug/sky.png" name="debugsky" id="0:99"/>' if DEBUG else "")
       + vm + converters + '</Rive>')

open("scene.rml", "w").write(doc)
print("ok", W, H, _n[0])
