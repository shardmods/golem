#!/usr/bin/env python3
"""Biome climate settings of the vanilla datapack (data/minecraft/worldgen/biome/*.json in the
client jar) -> crates/client/data/biome_climate_<ver>.txt, one line per biome:

    <name> <has_precipitation 0|1> <temperature as written> <temperature_modifier>

Read by crates/client/src/interact/weather.rs (Biome.getPrecipitationAt for Level.isRainingAt).
Usage: gen_biome_climate.py 26.2   (run from the repository root)
"""
import json
import sys
import zipfile

ver = sys.argv[1]
jar = zipfile.ZipFile(f"ref/jars/{ver}-client.jar")
prefix = "data/minecraft/worldgen/biome/"
rows = []
for name in sorted(jar.namelist()):
    if not name.startswith(prefix) or not name.endswith(".json") or "/" in name[len(prefix):]:
        continue
    d = json.loads(jar.read(name))
    biome = "minecraft:" + name[len(prefix):-len(".json")]
    rows.append(f"{biome} {int(bool(d['has_precipitation']))} {d['temperature']!r} {d.get('temperature_modifier', 'none')}")
with open(f"crates/client/data/biome_climate_{ver}.txt", "w") as f:
    f.write("\n".join(rows) + "\n")
print(f"{len(rows)} biomes")
