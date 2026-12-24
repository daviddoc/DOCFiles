#!/usr/bin/env python3
"""Hace docs/ayuda.html, la ayuda en un solo archivo, con docs/ayuda/ayuda.md y las capturas que tiene al lado.

Los atajos y el menú salen del código. Si hay una acción, un ajuste o un elemento del menú sin explicar, falla.
Con --comprobar no escribe nada: mira si está todo y si el HTML está al día."""
import base64, html, re, sys, unicodedata
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
UI = RAIZ / "crates/app-ui/src"
FUENTE = RAIZ / "docs/ayuda"
SALIDA = RAIZ / "docs/ayuda.html"

leer = lambda p: p.read_text(encoding="utf-8")
version = re.search(r'^version = "([^"]+)"', leer(RAIZ / "Cargo.toml"), re.M)[1]
config, ajustes, menu = leer(UI / "config.rs"), leer(UI / "settings.rs"), leer(UI / "menu.rs")
bloque = config.split("pub const ACTIONS")[1].split("\n];")[0]
ACCIONES = [(i, k.replace("\\\\", "\\"), t) for i, k, t in re.findall(r'\(Action::\w+, "(\w+)", "((?:[^"\\]|\\.)*)", "([^"]+)"\)', bloque)]
TECLAS = {i: k for i, k, _ in ACCIONES}
ELEMENTOS = re.findall(r'\("\w+", (?:if cfg!\(windows\) \{ "[^"]*" \} else \{ )?"([^"]+)"(?: \})?, Tool::\w+, (true|false)\)', menu.split("pub const ITEMS")[1].split("\n];")[0])
AJUSTES = [t for _, t in re.findall(r'Set::\w+, "([^"]+)", "([^"]+)"', ajustes)]
NOMBRES = {"Shift": "Mayús", "Left": "←", "Right": "→", "Up": "↑", "Home": "Inicio", "Delete": "Supr", "PageDown": "AvPág"}


def tecla(t):
    t = t.strip()
    partes = t.split(" ") if re.fullmatch(r"Ctrl [+\-0]", t) else [p for p in t.split("+")] if t != "+" else [t]
    return '<span class="k">' + "".join(f"<kbd>{html.escape(NOMBRES.get(p, p))}</kbd>" for p in partes) + "</span>"


def teclas(i):
    return " o ".join(tecla(k) for k in TECLAS[i].split(" | ")) if TECLAS[i] else ""


def linea(t):
    """Lo que puede haber dentro de una frase."""
    hechos = []
    def guarda(h):
        hechos.append(h)
        return f"\0{len(hechos) - 1}\0"
    t = re.sub(r"`([^`]+)`", lambda m: guarda(f"<code>{html.escape(m[1])}</code>"), t)
    t = re.sub(r"\[\[(.+?)\]\]", lambda m: guarda(tecla(m[1])), t)
    t = re.sub(r"\{\{(\w+)\}\}", lambda m: guarda(teclas(m[1]) or fallo(f"{m[1]} no tiene atajo")), t)
    t = re.sub(r"\*\*(.+?)\*\*", r"<b>\1</b>", html.escape(t, quote=False))
    return re.sub("\0(\\d+)\0", lambda m: hechos[int(m[1])], t)


def fallo(t):
    sys.exit(f"ayuda: {t}")


def ancla(t):
    t = unicodedata.normalize("NFD", t.lower())
    return re.sub(r"[^a-z0-9]+", "-", "".join(c for c in t if not unicodedata.combining(c))).strip("-")


def tabla(filas):
    celdas = [[c.strip().replace("\1", "|") for c in f.strip().strip("|").split("|")] if f.count("|") > 1 else [f] for f in (x.replace("\\|", "\1") for x in filas)]
    cab, cuerpo = celdas[0], celdas[2:]
    h = "".join(f"<th>{linea(c)}</th>" for c in cab)
    b = "".join("<tr>" + "".join(f"<td>{linea(c)}</td>" for c in f) + "</tr>" for f in cuerpo)
    return f'<div class="t"><table><thead><tr>{h}</tr></thead><tbody>{b}</tbody></table></div>'


def tabla_menu():
    f = lambda v: "".join(f"<li>{html.escape(t.rstrip('…'))}</li>" for t, p in ELEMENTOS if p == v)
    return f'<div class="dos"><div><p>Vienen puestos</p><ul>{f("true")}</ul></div><div><p>Vienen quitados</p><ul>{f("false")}</ul></div></div>'


def tabla_atajos():
    b = "".join(f"<tr><td>{html.escape(t)}</td><td>{teclas(i) or '<span class=no>sin atajo</span>'}</td><td><code>{i}</code></td></tr>" for i, _, t in ACCIONES)
    return f'<div class="t"><table class="atajos"><thead><tr><th>Acción</th><th>Atajo</th><th>En config.toml</th></tr></thead><tbody>{b}</tbody></table></div>'


def imagen(alt, nombre):
    f = FUENTE / f"{nombre}.webp"
    b = f.read_bytes()
    # Las medidas, para que la página no salte: un WebP con pérdidas las lleva aquí.
    w, h = (int.from_bytes(b[i:i + 2], "little") & 0x3FFF for i in (26, 28))
    return f'<figure><img loading="lazy" width="{w}" height="{h}" alt="{html.escape(alt)}" src="data:image/webp;base64,{base64.b64encode(b).decode()}"><figcaption>{html.escape(alt)}</figcaption></figure>'


def convertir(texto):
    capitulos, dichas = [], []
    cap = fun = None
    for trozo in re.split(r"\n\s*\n|\n(?=#)|(?<=\n)(?=\|)(?<!\|\n)", "\n" + texto.strip()):
        lineas = [l for l in trozo.strip("\n").split("\n") if l.strip()]
        while lineas and lineas[0].startswith("#"):
            t = lineas.pop(0)
            if t.startswith("## "):
                fun = {"t": t[3:], "id": ancla(t[3:]), "acc": [], "h": []}
                cap["f"].append(fun)
            else:
                cap = {"t": t[2:], "id": "c-" + ancla(t[2:]), "f": []}
                capitulos.append(cap)
        if lineas and lineas[0].startswith("@ "):
            fun["acc"] = lineas.pop(0)[2:].split()
            dichas += fun["acc"]
        while lineas:
            l = lineas[0]
            igual = lambda pat: [lineas.pop(0) for _ in range(next((i for i, x in enumerate(lineas) if not re.match(pat, x)), len(lineas)))]
            if l.startswith("|"):
                fun["h"].append(tabla(igual(r"\|")))
            elif l.startswith("- "):
                fun["h"].append("<ul>" + "".join(f"<li>{linea(x[2:])}</li>" for x in igual("- ")) + "</ul>")
            elif re.match(r"\d+\. ", l):
                fun["h"].append("<ol>" + "".join(f"<li>{linea(x.split('. ', 1)[1])}</li>" for x in igual(r"\d+\. ")) + "</ol>")
            elif m := re.fullmatch(r"!\[(.+)\]\((\w+)\)", l):
                lineas.pop(0)
                fun["h"].append(imagen(m[1], m[2]))
            elif l in ("{menu}", "{atajos}"):
                lineas.pop(0)
                fun["h"].append(tabla_menu() if l == "{menu}" else tabla_atajos())
            else:
                fun["h"].append(f"<p>{linea(lineas.pop(0))}</p>")
    return capitulos, dichas


def comprobar(texto, capitulos, dichas):
    mal = []
    todas = {i for i, _, _ in ACCIONES}
    mal += [f"la acción {i} no se explica" for i in todas - set(dichas)] + [f"no existe la acción {i}" for i in set(dichas) - todas]
    mal += [f"el ajuste «{t}» no se explica" for t in AJUSTES if f"| {t} |" not in texto]
    ids = [f["id"] for c in capitulos for f in c["f"]]
    mal += [f"hay dos apartados «{i}»" for i in {i for i in ids if ids.count(i) > 1}]
    titulos = {f["t"] for c in capitulos for f in c["f"]} | {c["t"] for c in capitulos}
    mal += [f"no existe el apartado «{t}»" for t in re.findall(r"[Mm]ira «([^»]+)»", texto) if t not in titulos and not any(x.startswith(t) for x in titulos)]
    if len(ACCIONES) < 60 or len(ELEMENTOS) < 29 or len(AJUSTES) < 28:
        mal.append(f"el código ha cambiado de forma y no se lee bien ({len(ACCIONES)} acciones, {len(ELEMENTOS)} elementos, {len(AJUSTES)} ajustes)")
    if mal:
        fallo("\n  ".join(["faltan cosas:"] + sorted(mal)))


def pagina(capitulos):
    indice = "".join(f'<li><a href="#{c["id"]}">{html.escape(c["t"])}</a><ul>' + "".join(f'<li><a href="#{f["id"]}">{html.escape(f["t"])}</a></li>' for f in c["f"]) + "</ul></li>" for c in capitulos)
    cuerpo = ""
    for c in capitulos:
        cuerpo += f'<section class="cap" id="{c["id"]}"><h2>{html.escape(c["t"])}</h2>'
        for f in c["f"]:
            k = [f'<li><span>{html.escape(t)}</span><span class="ks">{teclas(i) or "<span class=no>sin atajo</span>"}</span></li>' for i, _, t in ACCIONES if i in f["acc"]]
            cuerpo += f'<article id="{f["id"]}"><h3><a href="#{f["id"]}">{html.escape(f["t"])}</a></h3>' + (f'<ul class="acc">{"".join(k)}</ul>' if k else "") + "".join(f["h"]) + "</article>"
        cuerpo += "</section>"
    # «El título de otro apartado» lleva a él.
    sitios = {x["t"]: x["id"] for c in capitulos for x in [c, *c["f"]]}
    cuerpo = re.sub(r"([Mm]ira )«([^»<]+)»", lambda m: f'{m[1]}<a href="#{sitios[m[2]]}">{m[2]}</a>' if m[2] in sitios else m[0], cuerpo)
    icono = base64.b64encode((RAIZ / "crates/app-ui/iconos/docfiles.svg").read_bytes()).decode()
    p = leer(FUENTE / "plantilla.html")
    for k, v in {"VERSION": version, "ICONO": icono, "INDICE": indice, "CUERPO": cuerpo}.items():
        p = p.replace(f"%{k}%", v)
    return p


def main():
    texto = leer(FUENTE / "ayuda.md")
    capitulos, dichas = convertir(texto)
    comprobar(texto, capitulos, dichas)
    p = pagina(capitulos)
    n = sum(len(c["f"]) for c in capitulos)
    if "--comprobar" in sys.argv:
        if not SALIDA.exists() or leer(SALIDA) != p:
            fallo("docs/ayuda.html no está al día: python3 herramientas/ayuda.py")
        print("La ayuda está completa y al día")
    else:
        SALIDA.write_text(p, encoding="utf-8")
        print(f"{n} apartados, {len(ACCIONES)} acciones, {len(AJUSTES)} ajustes, {len(ELEMENTOS)} elementos del menú: {len(p.encode()) // 1024} KB")


main()
