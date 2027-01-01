#!/usr/bin/env python3
"""Verify the bilingual Vale release, or rebuild its six WebAssembly modules locally."""
import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parent
SOURCE = ROOT / "source"
PACK_DIR = "overrides/horizon-mods/"
API = "crates/horizon-mod-api"
SKIP = shutil.ignore_patterns(".git", ".horizon", ".DS_Store", "__pycache__", "target", "mod.wasm")


def require(ok, error):
    if not ok:
        raise ValueError(error)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def checked_module(data, name):
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        names = z.namelist()
        require(len(names) == len(set(names)), f"{name}: duplicate entry")
        require(z.testzip() is None, f"{name}: broken archive")
        cfg = tomllib.loads(z.read("horizon-mod.toml").decode())
        require(cfg["id"] == name, f"{name}: wrong module")
        if "wasm" in cfg:
            wasm = z.read("mod.wasm")
            require(hashlib.sha512(wasm).hexdigest() == cfg["wasm"]["sha512"], f"{name}: Wasm checksum mismatch")
        return cfg


def original(pack, release):
    raw = pack.read_bytes()
    sha = digest(raw)
    editions = release["editions"]
    language = next((code for code, meta in editions.items() if meta["sha256"] == sha), None)
    require(language in ("en_us", "ru_ru"), "Use the original vale.mrpack or vale-ru.mrpack for this release.")
    release["language"] = language
    release.update(editions[language])
    for key in release["overrides"]:
        require(not Path(key).is_absolute() and ".." not in Path(key).parts, "Invalid locale input")
        require((SOURCE / key).is_file(), f"Unknown locale input: {key}")
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        names = z.namelist()
        require(len(names) == len(set(names)), "Duplicate archive entry")
        require(z.testzip() is None, "Damaged player archive")
        index = json.loads(z.read("modrinth.index.json"))
        require(index["versionId"] == release["build"], "Player archive and source versions differ")
        require(index["dependencies"]["minecraft"] == release["minecraft"], "Unexpected game version")
        blobs = {Path(k).stem: z.read(k) for k in names if k.startswith(PACK_DIR) and k.endswith(".hmod")}
        require(blobs.keys() == release["modules"].keys(), "Module list does not match")
        for name, meta in release["modules"].items():
            require(digest(blobs[name]) == meta["sha256"], f"{name}: different package")
            cfg = checked_module(blobs[name], name)
            require(("wasm" in cfg) == ("source" in meta), f"{name}: unexpected module type")
    return raw


def verify(release, raw):
    for name, expected in release["files"].items():
        path = ROOT / name
        require(path.resolve() == path and path.is_relative_to(ROOT) and ".." not in path.parts, f"Invalid path: {name}")
        require(path.is_file() and digest(path.read_bytes()) == expected, f"Missing or changed file: {name}")
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        for name, meta in release["modules"].items():
            if "source" not in meta:
                continue
            base = SOURCE / meta["source"]
            with zipfile.ZipFile(io.BytesIO(z.read(PACK_DIR + name + ".hmod"))) as mod:
                for key in set(mod.namelist()) - {"uses.json", "mod.wasm"}:
                    relative = (Path(meta["source"]) / key).as_posix()
                    folder = ROOT / "localized" / release["language"] if relative in release["overrides"] else SOURCE
                    require((folder / relative).read_bytes() == mod.read(key), f"{name}: different {key}")
                wasm = mod.read("mod.wasm")
                for key in meta["embedded"]:
                    data = (base / key).read_bytes()
                    require(data and data in wasm, f"{name}: missing embedded {key}")
        for name in release["notices"]:
            require((ROOT / name).read_bytes() == z.read("overrides/vale-notices/" + name), f"Different notice: {name}")
    print(f"Verified {release['build']}, {len(release['modules'])} modules and {len(release['files'])} release files.")


def build_module(stage, name, meta, release, custom_api):
    folder = stage / meta["source"]
    cargo = folder / "Cargo.toml"
    manifest = cargo.read_text(encoding="utf-8")
    require(tomllib.loads(manifest)["package"]["metadata"]["horizon"]["sdk"] == release["sdk"],
            f"{name}: SDK revision mismatch")
    if custom_api:
        # Point both normal and development dependencies at the caller's copy.
        # Horizon still uses its own SDK for build metadata and dependency pins.
        replacement = Path(os.path.relpath(stage / "local-api" / API, folder)).as_posix()
        needle = ".horizon/sdk/api/" + API
        require(needle in manifest, f"{name}: missing Horizon API dependency")
        cargo.write_text(manifest.replace(needle, replacement), encoding="utf-8")
    print(f"Building {name}...", flush=True)
    subprocess.run(["cargo", "+" + release["rust"], "horizon-mod", "build", "--wasm"], cwd=folder, check=True)
    data = (folder / "target/horizon-mod" / (name + ".hmod")).read_bytes()
    cfg = checked_module(data, name)
    require("wasm" in cfg and cfg["version"] == meta["version"], f"{name}: unexpected version or missing Wasm")
    return data


def package(raw, output, modules):
    # Keep the starting world, resource modules, shaders, settings and notices intact.
    # Never extract or execute anything from the input archive.
    with zipfile.ZipFile(io.BytesIO(raw)) as src, zipfile.ZipFile(output, "x", zipfile.ZIP_DEFLATED) as target:
        index = json.loads(src.read("modrinth.index.json"))
        index["versionId"] = "local-" + digest(b"".join(modules[k] for k in sorted(modules)))[:12]
        index["name"] = index["name"].rsplit(" ", 1)[0] + " " + index["versionId"]
        replacements = {PACK_DIR + name + ".hmod": value for name, value in modules.items()}
        replacements["modrinth.index.json"] = json.dumps(index).encode()
        for entry in src.infolist():
            key = entry.filename
            target.writestr(entry, replacements[key] if key in replacements else src.read(entry))


def rebuild(release, raw, api, output, jobs):
    if api:
        api = api.resolve()
        require((api / API / "Cargo.toml").is_file(), "--api must point to the unpacked API root containing crates/")
    require(not output.exists() and not output.is_symlink(), "Choose a new output file.")
    with tempfile.TemporaryDirectory(prefix="vale-") as temp:
        stage = Path(temp)
        shutil.copytree(SOURCE, stage, dirs_exist_ok=True, ignore=SKIP)
        for key in release["overrides"]:
            shutil.copyfile(ROOT / "localized" / release["language"] / key, stage / key)
        if api:
            require(not stage.resolve().is_relative_to(api), "Use the API directory, not its parent or the temp root.")
            shutil.copytree(api, stage / "local-api", ignore=SKIP)
        with ThreadPoolExecutor(max_workers=jobs) as pool:
            tasks = {
                name: pool.submit(build_module, stage, name, info, release, api is not None)
                for name, info in release["modules"].items() if "source" in info
            }
            rebuilt = {name: task.result() for name, task in tasks.items()}
        result = stage / "vale-local.mrpack"
        package(raw, result, rebuilt)
        output.parent.mkdir(parents=True, exist_ok=True)
        with result.open("rb") as source, output.open("xb") as dest:
            shutil.copyfileobj(source, dest)
    print(f"Wrote {output} with {len(rebuilt)} rebuilt modules. This is a local build.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="The original vale.mrpack or vale-ru.mrpack")
    parser.add_argument("--check", action="store_true", help="Check the archive and unmodified inputs without compiling")
    parser.add_argument("--api", type=Path, help="Rebuild against your copy of the Horizon API source")
    parser.add_argument("--jobs", type=int, choices=range(1, 7), default=1, help="Concurrent module builds (default 1)")
    parser.add_argument("--output", type=Path, help="New .mrpack path. Nothing is overwritten.")
    args = parser.parse_args()
    if args.check and (args.output or args.api):
        parser.error("--check does not build. Omit --output and --api.")
    if not args.check and not args.output:
        parser.error("Use --check or specify a new --output file.")
    release = json.loads((ROOT / "release.json").read_text(encoding="utf-8"))
    raw = original(args.archive, release)
    if args.check:
        verify(release, raw)
    else:
        rebuild(release, raw, args.api, args.output, args.jobs)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, zipfile.BadZipFile, subprocess.CalledProcessError) as e:
        sys.exit(str(e))
