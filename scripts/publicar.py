#!/usr/bin/env python3
"""Publicación de una versión. Lo llaman los flujos de .github/workflows.

    publicar.py manifiesto <archivo> <sistema> <arquitectura> <tag>
        Deja al lado una copia con su nombre de versión (DOCFiles-0.16.0-linux-x86_64) y su .json (DOCFiles-linux-x86_64.json).
    publicar.py subir <archivo> <sistema> <arquitectura> <tag>
        Lo mismo, y los sube a la release.
    publicar.py paquete <archivo> <tag>
        Sube el ZIP de Windows, que es para la primera instalación y no lleva .json.
    publicar.py comprobar <tag>
        Comprueba que la release está completa y que sus datos cuadran.
    publicar.py transicion <tag>
        Para la 0.15.3 y anteriores, que solo leen la release «ultima»: deja allí esta versión con los nombres y el formato de entonces. Se
        actualizan una vez y pasan al sistema nuevo.

Una release publicada no se cambia nunca: solo se sube a un borrador. Necesita `gh` y GH_TOKEN con permiso de escritura.
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import version as V  # noqa: E402

SISTEMAS = {"linux": ("x86_64", ""), "windows": ("x64", ".exe")}
ANTIGUOS = {"linux": "DOCFiles-linux", "windows": "DOCFiles.exe"}
# Las antiguas solo comparan este número.
MUY_ALTO = 1_000_000


def binario(v, sistema):
    arq, ext = SISTEMAS[sistema]
    return f"DOCFiles-{v}-{sistema}-{arq}{ext}"


def lista(sistema):
    return f"DOCFiles-{sistema}-{SISTEMAS[sistema][0]}.json"


def paquete_de(v):
    return f"DOCFiles-{v}-windows-x64.zip"


def gh(*a, **k):
    return subprocess.run(["gh", *a], check=True, text=True, **k)


def release(tag):
    return json.loads(gh("release", "view", tag, "--json", "isDraft,assets", stdout=subprocess.PIPE).stdout)


def suma(f):
    return hashlib.sha256(Path(f).read_bytes()).hexdigest()


def commit():
    """El de lo que se compila. GITHUB_SHA no vale: al publicar es el de antes de subir la versión."""
    return subprocess.run(["git", "rev-parse", "--short=7", "HEAD"], cwd=V.RAIZ, capture_output=True, text=True, check=True).stdout.strip()


def en_borrador(tag):
    if tag != f"v{V.actual()}":
        sys.exit(f"La etiqueta {tag} no es la de la versión del programa ({V.actual()})")
    if not release(tag)["isDraft"]:
        sys.exit(f"La {tag} ya está publicada y no se cambia: publica otra versión")


def manifiesto(archivo, sistema, arq, tag):
    if SISTEMAS.get(sistema, ("",))[0] != arq:
        sys.exit(f"Sistema o arquitectura desconocidos: {sistema} {arq}")
    v = tag.removeprefix("v")
    archivo = Path(archivo)
    copia, js = archivo.with_name(binario(v, sistema)), archivo.with_name(lista(sistema))
    shutil.copyfile(archivo, copia)
    datos = {
        "version": v,
        "compilacion": int(os.environ.get("GITHUB_RUN_NUMBER", "0")),
        "commit": commit(),
        "fecha": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "plataforma": sistema,
        "arquitectura": arq,
        "canal": "estable",
        "archivo": copia.name,
        "tamano": copia.stat().st_size,
        "sha256": suma(copia),
        "tag": tag,
    }
    js.write_text(json.dumps(datos, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(js.read_text(encoding="utf-8"))
    return copia, js


def subir(archivo, sistema, arq, tag):
    en_borrador(tag)
    copia, js = manifiesto(archivo, sistema, arq, tag)
    gh("release", "upload", tag, str(copia), str(js), "--clobber")


def paquete(archivo, tag):
    en_borrador(tag)
    copia = Path(archivo).with_name(paquete_de(tag.removeprefix("v")))
    shutil.copyfile(archivo, copia)
    gh("release", "upload", tag, str(copia), "--clobber")


def comprobar(tag):
    v = tag.removeprefix("v")
    hay = {a["name"]: a["size"] for a in release(tag)["assets"]}
    mal = [n for n in [paquete_de(v), *(f(s) for s in SISTEMAS for f in (lambda s: binario(v, s), lista))] if not hay.get(n)]
    if mal:
        sys.exit(f"Faltan en la {tag}: {', '.join(mal)}")
    with tempfile.TemporaryDirectory() as d:
        for s, (arq, _) in SISTEMAS.items():
            gh("release", "download", tag, "--pattern", lista(s), "--dir", d)
            m = json.loads(Path(d, lista(s)).read_text(encoding="utf-8"))
            debe = {"version": v, "tag": tag, "plataforma": s, "arquitectura": arq, "archivo": binario(v, s), "tamano": hay[binario(v, s)]}
            raro = [k for k, x in debe.items() if m.get(k) != x]
            if raro:
                sys.exit(f"{lista(s)}: no cuadra {', '.join(raro)}")
    print(f"La {tag} está completa")


def transicion(tag):
    if subprocess.run(["gh", "release", "view", "ultima"], capture_output=True).returncode:
        return print("No hay release «ultima»: nada que hacer")
    v = tag.removeprefix("v")
    with tempfile.TemporaryDirectory() as d:
        archivos, listas = [], []
        for s in SISTEMAS:
            gh("release", "download", tag, "--pattern", binario(v, s), "--dir", d)
            f = Path(d, ANTIGUOS[s])
            Path(d, binario(v, s)).rename(f)
            js = Path(d, f"DOCFiles-{s}.json")
            js.write_text(json.dumps({"plataforma": s, "version": v, "compilacion": MUY_ALTO, "commit": commit(), "archivo": f.name, "tamano": f.stat().st_size, "sha256": suma(f)}, indent=2) + "\n", encoding="utf-8")
            archivos.append(str(f))
            listas.append(str(js))
        gh("release", "download", tag, "--pattern", paquete_de(v), "--dir", d)
        z = Path(d, "DOCFiles-windows.zip")
        Path(d, paquete_de(v)).rename(z)
        # Primero los programas: los .json no deben anunciar algo que aún no está.
        gh("release", "upload", "ultima", *archivos, str(z), "--clobber")
        gh("release", "upload", "ultima", *listas, "--clobber")
    print(f"«ultima» lleva la {v}")


if __name__ == "__main__":
    ordenes = {"manifiesto": (manifiesto, 4), "subir": (subir, 4), "paquete": (paquete, 2), "comprobar": (comprobar, 1), "transicion": (transicion, 1)}
    f, n = ordenes.get(sys.argv[1] if len(sys.argv) > 1 else "", (None, 0))
    if not f or len(sys.argv) != n + 2:
        sys.exit(__doc__)
    f(*sys.argv[2:])
