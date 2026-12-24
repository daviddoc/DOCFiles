#!/usr/bin/env python3
"""Junta las licencias de todo lo que lleva dentro el ejecutable, en Linux y en Windows.

Escribe LICENCIAS.txt, que va en los paquetes, y crates/app-ui/licencias.z, que va dentro del programa.
Hay que volver a ejecutarlo al cambiar las dependencias. `--comprobar`: solo dice si esta al dia.
"""
import json, os, subprocess, sys, textwrap, zlib

RAIZ = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DESTINOS = ["x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]


def paquetes(destino):
    """Los que se enlazan de verdad: ni los de compilar ni los de probar."""
    m = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", destino], cwd=RAIZ))
    por = {p["id"]: p for p in m["packages"]}
    nodos = {n["id"]: n for n in m["resolve"]["nodes"]}
    pila = [i for i in m["workspace_members"] if por[i]["name"] == "docfiles"]
    vistos = set()
    while pila:
        i = pila.pop()
        if i in vistos or any("proc-macro" in t["kind"] for t in por[i]["targets"]):
            continue
        vistos.add(i)
        pila += [d["pkg"] for d in nodos[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    return {i: por[i] for i in vistos if por[i]["source"]}


def textos(p):
    d = os.path.dirname(p["manifest_path"])
    nombres = [n for n in os.listdir(d) if n.lower().split(".")[0].split("-")[0].split("_")[0] in ("license", "licence", "copying", "unlicense", "notice", "copyright")]
    if p.get("license_file"):
        nombres.append(p["license_file"])
    out = []
    for n in sorted(set(nombres)):
        f = os.path.join(d, n)
        if os.path.isdir(f):
            out += [open(os.path.join(f, x), encoding="utf-8", errors="replace").read() for x in sorted(os.listdir(f))]
        elif os.path.isfile(f):
            out.append(open(f, encoding="utf-8", errors="replace").read())
    # Lo que algunas llevan dentro de otros.
    for r, ds, fs in os.walk(d):
        ds[:] = sorted(x for x in ds if x not in ("tests", "assets", "npm", "examples", "benches"))
        if r != d:
            out += [open(os.path.join(r, x), encoding="utf-8", errors="replace").read() for x in sorted(fs) if x.split(".")[0].split("-")[0].upper() in ("LICENSE", "COPYING", "COPYRIGHT", "NOTICE")]
    return out


def ajusta(t):
    v = []
    for l in t.replace("\r", "").replace("\t", "    ").strip().split("\n"):
        v += textwrap.wrap(l, 100, drop_whitespace=False, replace_whitespace=False) or [""] if len(l) > 100 else [l.rstrip()]
    return "\n".join(x.rstrip() for x in v)


def informe():
    todos = {}
    for d in DESTINOS:
        todos.update(paquetes(d))
    lista = sorted(todos.values(), key=lambda p: (p["name"].lower(), p["version"]))
    out = ["DOCFiles es software libre con licencia MIT. Lleva dentro el trabajo de otras personas, que se", "enumera aquí con sus licencias. Donde se puede elegir entre varias, valen todas las que se indican.", ""]
    propios = [("rustyfiles", "MIT", "crates/core-docs/LICENSE-rustyfiles"), ("Letra DejaVu Sans Mono", "Bitstream Vera y Arev", "crates/app-ui/letras/LICENSE-DejaVu")]
    out += [f"  {n}: {l}" for n, l, _ in propios]
    # La MPL pide decir donde esta el codigo.
    donde = lambda p: f" (código sin cambios en https://crates.io/crates/{p['name']}/{p['version']})" if "MPL" in (p["license"] or "") else ""
    out += [x for p in lista for x in textwrap.wrap(f"{p['name']} {p['version']}: {p['license'] or 'ver su texto'}{donde(p)}", 100, initial_indent="  ", subsequent_indent="    ", break_long_words=False, break_on_hyphens=False)]
    grupos, sin = {}, []
    for n, _, f in propios:
        grupos.setdefault(ajusta(open(os.path.join(RAIZ, f), encoding="utf-8", errors="replace").read()), []).append(n)
    for p in lista:
        t = textos(p)
        if not t:
            sin.append(p)
        for x in t:
            v = grupos.setdefault(ajusta(x), [])
            if p["name"] not in v:
                v.append(p["name"])
    if sin:
        out += ["", "Estas no traen el texto de su licencia: valen los textos generales de más abajo, con sus autores.", ""]
        out += [x for p in sin for x in textwrap.wrap(f"{p['name']}: {p['license']}. {', '.join(p['authors']) or p['repository'] or ''}", 100, initial_indent="  ", subsequent_indent="    ")]
    for t, n in sorted(grupos.items(), key=lambda x: (-len(x[1]), x[1][0].lower())):
        out += ["", "=" * 100] + textwrap.wrap(", ".join(n), 100) + ["=" * 100, "", t]
    return "\n".join(out) + "\n", len(lista), [p["name"] + " " + (p["license"] or "?") for p in sin]


t, n, sin = informe()
f, z = os.path.join(RAIZ, "LICENCIAS.txt"), os.path.join(RAIZ, "crates/app-ui/licencias.z")
if "--comprobar" in sys.argv:
    # Solo la lista: los textos pueden cambiar de sitio segun el sistema.
    cabeza = lambda s: [l for l in s.split("=" * 100)[0].splitlines() if l.strip()]
    if not os.path.exists(f) or cabeza(open(f, encoding="utf-8").read()) != cabeza(t):
        sys.exit("LICENCIAS.txt no está al día: ejecuta herramientas/licencias.py")
    print("Al día:", n, "librerías")
else:
    open(f, "w", encoding="utf-8", newline="\n").write(t)
    open(z, "wb").write(zlib.compress(t.encode(), 9))
    print(n, "librerías;", len(t) // 1024, "KB;", os.path.getsize(z) // 1024, "KB comprimido")
    print("Sin texto:", sin)
