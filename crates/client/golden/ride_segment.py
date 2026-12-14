#!/usr/bin/env python3
# Usage: python3 crates/client/golden/ride_segment.py <tape> <first riding tick> <last tick> > seg.txt
#        GOLDEN_OUT=/dev/null heavy crates/client/golden/run.sh <ver> GenRideCheck seg.txt sens frames
# Extract the riding segment of a tape for GenRideCheck:
#   start <yawbits> <pitchbits> <boatyawbits>        (first riding tick's MoveRot / MoveVehicle)
#   tick <t> <inflags> <want MoveRot yaw bits> <want MoveVehicle yaw bits>
#   turn <dx> <dy>                                     (after the preceding tick)
import sys, subprocess, re, os
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..', '..', 'lab'))
import tapetool
tape, t0, t1 = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
# inbound packets the vehicle code reacts to, replayed into the real ClientPacketListener
INBOUND = {'move_vehicle', 'set_entity_motion', 'entity_position_sync', 'teleport_entity', 'player_position'}
recs = tapetool.load(tape)
names = tapetool.Names(tapetool.meta_of(recs).get('game.version', '26.2'))
player_id = None
inbound = {}  # tick -> list of hex frames (between that tick and the next)
tick = -1
for nanos, tag, e in recs:
    if tag == 'TickStart':
        tick = e['tick']
    elif tag == 'PacketIn':
        n = tapetool.pname(names, e, 'clientbound')
        if n == 'login' and player_id is None:
            f = e['frame']
            # varint packet id, then int32 player id
            i = 0
            while f[i] & 0x80: i += 1
            player_id = int.from_bytes(f[i + 1:i + 5], 'big', signed=True)
        if n in INBOUND and t0 <= tick <= t1:
            inbound.setdefault(tick, []).append(e['frame'].hex())
out = subprocess.run(['python3', 'lab/tapetool.py', 'dump', tape, '--from', str(t0), '--to', str(t1)], capture_output=True, text=True).stdout
ticks = {}
order = []
cur = None
for line in out.splitlines():
    m = re.search(r' t(\d+) ', line)
    if not m: continue
    t = int(m.group(1))
    d = ticks.setdefault(t, {'rot': None, 'veh': None, 'in': None, 'turns': [], 'vehpos': None})
    if t not in order: order.append(t)
    if 'play:move_player_rot ' in line:
        h = line.split()[-1]; d['rot'] = (h[2:10], h[10:18])
    elif 'play:move_vehicle ' in line:
        h = line.split()[-1]; d['veh'] = h[2+48:2+56]; d['vehpos'] = h[2:2+48]
    elif ' state ' in line:
        mm = re.search(r'in=0x([0-9a-f]+)', line); d['in'] = int(mm.group(1), 16) if mm else 0
    elif 'kind=Turn' in line:
        mm = re.search(r'dx=(\S+) dy=(\S+)', line); d['turns'].append((mm.group(1), mm.group(2)))
    elif 'FrameStart' in line:
        d['turns'].append(('frame', None))
first = order[0]
print('start', ticks[first]['rot'][0], ticks[first]['rot'][1], ticks[first]['veh'], ticks[first]['in'], player_id, ticks[first]['vehpos'])
for tt in order[0:]:
    d = ticks[tt]
    if tt != first:
        print('tick', tt, d['in'], d['rot'][0] if d['rot'] else '-', (d['vehpos'] + d['veh']) if d['veh'] else '-')
    for hx in inbound.get(tt, []):
        print('in', hx)
    for dx, dy in d['turns']:
        if dx == 'frame':
            print('frame')
        else:
            print('turn', dx, dy)
