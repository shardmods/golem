#!/usr/bin/env python3
"""Installs everything a lab sandbox needs under $LAB (default /home/user/lab). Stdlib only.

  install.py jdk                 Temurin JDK 25 -> $LAB/jdk
  install.py version 26.2 ...    vanilla client + server of each version:
                                   $LAB/versions/<v>/{client.jar,server.jar,launch.json}
                                   $LAB/libraries (shared maven layout), $LAB/assets (shared)

Everything is the unmodified official distribution (piston-meta, hash-checked). No mod loader.
launch.json holds the classpath, main class and asset index the vanilla launcher would use.
"""
import concurrent.futures
import hashlib
import io
import json
import os
import sys
import tarfile
import time
import urllib.request
import zipfile
from pathlib import Path

LAB = Path(os.environ.get("LAB", "/home/user/lab"))
UA = {"User-Agent": "lab-installer/1.0"}
JDK_RELEASE = "jdk-25.0.5+8"
MIRRORS = {"https://libraries.minecraft.net/": "https://repo1.maven.org/maven2/"}
OPTIONAL = ("com/mojang/jtracy/",)


def fetch(url, tries=4, timeout=60):
    for attempt in range(tries):
        try:
            with urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=timeout) as r:
                return r.read()
        except OSError:
            if attempt == tries - 1:
                raise
            time.sleep(1 + attempt * 2)


def download(url, target, sha1=None):
    if target.exists() and (sha1 is None or hashlib.sha1(target.read_bytes()).hexdigest() == sha1):
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    urls = [url] + [m + url[len(p):] for p, m in MIRRORS.items() if url.startswith(p) and sha1]
    for u in urls:
        try:
            data = fetch(u)
            break
        except OSError:
            if u == urls[-1]:
                raise
    if sha1 and hashlib.sha1(data).hexdigest() != sha1:
        raise RuntimeError(f"checksum mismatch: {target}")
    tmp = target.with_name(target.name + ".part")
    tmp.write_bytes(data)
    tmp.rename(target)


def allowed(lib, system="linux"):
    ok = not lib.get("rules")
    for rule in lib.get("rules", []):
        if rule.get("os", {}).get("name", system) == system:
            ok = rule["action"] == "allow"
    return ok


def install_jdk():
    java = LAB / "jdk" / "bin" / "java"
    if java.exists():
        return
    url = (f"https://api.adoptium.net/v3/assets/release_name/eclipse/{JDK_RELEASE.replace('+', '%2B')}"
           f"?architecture=x64&image_type=jdk&os=linux")
    pkg = json.loads(fetch(url))["binaries"][0]["package"]
    print(f"downloading {JDK_RELEASE} ({pkg['size'] // 2**20} MB)", flush=True)
    data = fetch(pkg["link"], timeout=600)
    if hashlib.sha256(data).hexdigest() != pkg["checksum"]:
        raise SystemExit("JDK checksum mismatch")
    tmp = LAB / "jdk.tmp"
    tmp.mkdir(parents=True, exist_ok=True)
    with tarfile.open(fileobj=io.BytesIO(data)) as t:
        t.extractall(tmp, filter="tar")
    top, = tmp.iterdir()
    top.rename(LAB / "jdk")
    tmp.rmdir()


def install_version(version):
    manifest = json.loads(fetch("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"))
    meta = json.loads(fetch(next(v for v in manifest["versions"] if v["id"] == version)["url"]))
    vdir = LAB / "versions" / version
    client, server = vdir / "client.jar", vdir / "server.jar"
    jobs = [(meta["downloads"]["client"]["url"], client, meta["downloads"]["client"]["sha1"]),
            (meta["downloads"]["server"]["url"], server, meta["downloads"]["server"]["sha1"])]
    classpath = []
    for lib in meta["libraries"]:
        art = lib.get("downloads", {}).get("artifact")
        if art and allowed(lib):
            path = LAB / "libraries" / art["path"]
            jobs.append((art["url"], path, art["sha1"]))
            classpath.append(str(path))
    classpath.append(str(client))
    idx = meta["assetIndex"]
    idx_path = LAB / "assets" / "indexes" / (idx["id"] + ".json")
    download(idx["url"], idx_path, idx["sha1"])
    for obj in json.loads(idx_path.read_text())["objects"].values():
        h = obj["hash"]
        jobs.append((f"https://resources.download.minecraft.net/{h[:2]}/{h}", LAB / "assets" / "objects" / h[:2] / h, h))
    missing = [j for j in jobs if not j[1].exists()]
    print(f"{version}: downloading {len(missing)} files", flush=True)

    def get(job):
        try:
            download(*job)
        except OSError as e:
            if not any(o in job[0] for o in OPTIONAL):
                raise
            print(f"skipping optional {job[1].name}: {e}", flush=True)
            classpath.remove(str(job[1]))

    with concurrent.futures.ThreadPoolExecutor(max_workers=16) as pool:
        list(pool.map(get, missing))
    with zipfile.ZipFile(client) as z:
        v = json.loads(z.read("version.json"))
    launch = {"version": version, "classpath": classpath, "mainClass": meta["mainClass"], "assetIndex": idx["id"],
              "dataVersion": v["world_version"], "protocol": v["protocol_version"],
              "javaMajor": meta.get("javaVersion", {}).get("majorVersion")}
    (vdir / "launch.json").write_text(json.dumps(launch, indent=1))
    print(f"{version}: ok (protocol {v['protocol_version']}, data {v['world_version']}, main {meta['mainClass']})", flush=True)


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    if sys.argv[1] == "jdk":
        install_jdk()
    elif sys.argv[1] == "version":
        for v in sys.argv[2:]:
            install_version(v)
    else:
        raise SystemExit(__doc__)
