#!/usr/bin/env python3
"""Round four, the golem-only pairs: for every run of a boat_grim2.py directory, the milliseconds
from the first chunk to `player_loaded`, Grim's transaction pings in between, and the position
packets in the 3 s after. Real client from outA/run*/*.tape, golem from the packet traces
(GOLEM_TRACE_DIR) under compare/run*/*/trace.

    python3 r4_loaded.py RUN_DIR
"""
import json, sys, glob
from pathlib import Path
ROOT = Path(__file__).resolve().parents[4]
sys.path.insert(0, str(ROOT / "lab")); import tapetool as T
RUN = sys.argv[1]
p = json.load(open(ROOT / "lab/packets/26.2.json"))["play"]
CH=p['clientbound']['minecraft:level_chunk_with_light']['protocol_id']; PING=p['clientbound']['minecraft:ping']['protocol_id']; PP=p['clientbound']['minecraft:player_position']['protocol_id']
PL=p['serverbound']['minecraft:player_loaded']['protocol_id']
def vi(b):
    v=s=i=0
    while True:
        x=b[i];i+=1;v|=(x&0x7f)<<s;s+=7
        if not x&0x80: return v
def summarize(ev):  # ev: [(ms, dir, id)]
    t_ch=next(t for t,d,i in ev if d=="in" and i==CH)
    t_pl=next(t for t,d,i in ev if d=="out" and i==PL)
    pings=sum(1 for t,d,i in ev if d=="in" and i==PING and t_ch<=t<t_pl)
    pp=sum(1 for t,d,i in ev if d=="in" and i==PP and t_pl<=t<t_pl+3000)
    return round(t_pl-t_ch,1), pings, pp
print("real client: ms from first chunk to player_loaded, pings in between, position packets in the 3 s after")
for f in sorted(glob.glob(f'{RUN}/outA/run*/*.tape')):
    ev=[]
    for ns,tag,e in T.records(open(f,'rb').read()):
        if tag in("PacketIn","PacketOut") and e["proto"]==4:
            ev.append((ns/1e6,"in" if tag=="PacketIn" else "out",vi(e["frame"])))
    print(" ",f.split('/')[-2],f.split('/')[-1][:12],summarize(ev))
print("golem:")
for f in sorted(glob.glob(f'{RUN}/compare/run*/*/trace/*.trace')):
    ev=[]
    for l in open(f):
        l=l.split()
        if l[2]!="Play": continue
        ev.append((int(l[0])/1e3,l[1],int(l[3]) if l[1]=="in" else vi(bytes.fromhex(l[3]))))
    print(" ",f.split('/')[-4],f.split('/')[-3][:12],summarize(ev))
