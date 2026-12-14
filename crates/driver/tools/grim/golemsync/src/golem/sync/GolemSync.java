package golem.sync;

import com.github.retrooper.packetevents.PacketEvents;
import com.github.retrooper.packetevents.event.PacketListener;
import com.github.retrooper.packetevents.event.PacketListenerPriority;
import com.github.retrooper.packetevents.event.PacketReceiveEvent;
import com.github.retrooper.packetevents.event.PacketSendEvent;
import com.github.retrooper.packetevents.protocol.packettype.PacketType;
import org.bukkit.Bukkit;
import org.bukkit.command.Command;
import org.bukkit.command.CommandSender;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.EventPriority;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerTeleportEvent;
import org.bukkit.plugin.java.JavaPlugin;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayDeque;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;

/**
 * Counts each player's client ticks (ServerboundClientTickEndPacket, one per client tick) and runs
 * a replayed script's console steps on the recorded tick.
 *
 * `golemsync arm P FILE`: FILE has lines "K<TAB>command" (K = script tick the step ran before,
 * from the tape). The current count becomes the base, and P is sent the chat line "golem-sync";
 * the replaying bot starts its script with the first tick after it sees that line (script tick 0 =
 * client tick base+1). A step at K is dispatched on the server tick after the client's tick
 * base+K ended: what the lab's console fifo does for the real client (the step is written when
 * the client starts tick K, the server reads it on its next tick).
 */
public final class GolemSync extends JavaPlugin implements PacketListener, Listener {
    private final Map<UUID, AtomicLong> ticks = new ConcurrentHashMap<>();
    private final Map<UUID, Armed> armed = new ConcurrentHashMap<>();
    /** Per player: send times (ms) of recent chunk packets, for correlating position packets. */
    private final Map<UUID, ArrayDeque<Long>> chunks = new ConcurrentHashMap<>();

    /**
     * Every outbound player_position, with the client tick count, the chunk packets sent to the
     * player in the 3 s before, and who wrote it: the stack at encode time names the writer when
     * it wrote from the network thread (Grim does); a send queued from the main thread (vanilla
     * teleports) shows no game or plugin frames.
     */
    @Override
    public void onPacketSend(PacketSendEvent e) {
        if (e.getUser() == null || e.getUser().getUUID() == null) return;
        UUID id = e.getUser().getUUID();
        long now = System.currentTimeMillis();
        if (e.getPacketType() == PacketType.Play.Server.CHUNK_DATA) {
            ArrayDeque<Long> q = chunks.computeIfAbsent(id, k -> new ArrayDeque<>());
            synchronized (q) { q.addLast(now); while (!q.isEmpty() && now - q.peekFirst() > 3000) q.pollFirst(); }
            return;
        }
        if (e.getPacketType() != PacketType.Play.Server.PLAYER_POSITION_AND_LOOK) return;
        ArrayDeque<Long> q = chunks.get(id);
        int recent = 0;
        if (q != null) synchronized (q) { for (long t : q) if (now - t <= 3000) recent++; }
        AtomicLong n = ticks.get(id);
        StringBuilder sb = new StringBuilder("golemsync position_out ").append(e.getUser().getName()).append(" ms ").append(now)
            .append(" client_tick ").append(n == null ? -1 : n.get()).append(" chunks_3s ").append(recent);
        try {
            // Same teleport id twice = vanilla's resend of an unconfirmed teleport; a new id = a new teleport.
            var w = new com.github.retrooper.packetevents.wrapper.play.server.WrapperPlayServerPlayerPositionAndLook(e);
            sb.append(" id ").append(w.getTeleportId()).append(String.format(" pos %.3f %.3f %.3f rel %d", w.getX(), w.getY(), w.getZ(), w.getRelativeMask()));
        } catch (Throwable t) {
            sb.append(" id ? (").append(t.getClass().getSimpleName()).append(')');
        }
        sb.append(" writer");
        int k = 0;
        for (StackTraceElement f : new Throwable().getStackTrace()) {
            String c = f.getClassName();
            if (c.startsWith("golem.") || c.startsWith("io.netty") || c.startsWith("java.") || c.startsWith("jdk.")
                || c.startsWith("com.github.retrooper.packetevents") || c.startsWith("io.github.retrooper")) continue;
            sb.append(k == 0 ? " " : " <- ").append(c.substring(c.lastIndexOf('.') + 1)).append('.').append(f.getMethodName()).append(':').append(f.getLineNumber());
            if (++k == 8) break;
        }
        if (k == 0) sb.append(" (queued from another thread: no plugin/game frame on the network thread)");
        getLogger().info(sb.toString());
    }

    private static final class Armed {
        final long base;
        final ArrayDeque<long[]> at = new ArrayDeque<>();
        final ArrayDeque<String> cmds = new ArrayDeque<>();
        Armed(long base) { this.base = base; }
    }

    @Override
    public void onEnable() {
        PacketEvents.getAPI().getEventManager().registerListener(this, PacketListenerPriority.MONITOR);
        getServer().getPluginManager().registerEvents(this, this);
    }

    /** Every server teleport of a player, with its cause; for internal ones (not a command or an
     *  ender pearl) the calling code, so a setback can be traced to the code that sent it. */
    @EventHandler(priority = EventPriority.MONITOR)
    public void onTeleport(PlayerTeleportEvent e) {
        StringBuilder sb = new StringBuilder("golemsync teleport ").append(e.getPlayer().getName()).append(" cause ").append(e.getCause())
            .append(" from ").append(fmt(e.getFrom())).append(" to ").append(fmt(e.getTo())).append(" cancelled ").append(e.isCancelled());
        if (e.getCause() != PlayerTeleportEvent.TeleportCause.COMMAND && e.getCause() != PlayerTeleportEvent.TeleportCause.ENDER_PEARL) {
            int n = 0;
            for (StackTraceElement f : new Throwable().getStackTrace()) {
                String c = f.getClassName();
                if (c.startsWith("golem.") || c.startsWith("org.bukkit.plugin") || c.contains("EventBus") || c.contains("PluginManager") || c.contains("event.")) continue;
                sb.append(n == 0 ? " at " : " <- ").append(c.substring(c.lastIndexOf('.') + 1)).append('.').append(f.getMethodName()).append(':').append(f.getLineNumber());
                if (++n == 6) break;
            }
        }
        getLogger().info(sb.toString());
    }

    private static String fmt(org.bukkit.Location l) {
        return l == null ? "null" : String.format("%.3f %.3f %.3f", l.getX(), l.getY(), l.getZ());
    }

    @Override
    public void onPacketReceive(PacketReceiveEvent e) {
        if (e.getPacketType() != PacketType.Play.Client.CLIENT_TICK_END || e.getUser() == null || e.getUser().getUUID() == null) return;
        UUID id = e.getUser().getUUID();
        long n = ticks.computeIfAbsent(id, k -> new AtomicLong()).incrementAndGet();
        Armed a = armed.get(id);
        if (a == null) return;
        synchronized (a) {
            while (!a.at.isEmpty() && n - a.base >= a.at.peekFirst()[0]) {
                a.at.pollFirst();
                String cmd = a.cmds.pollFirst();
                Bukkit.getScheduler().runTask(this, () -> Bukkit.dispatchCommand(Bukkit.getConsoleSender(), cmd));
            }
            if (a.at.isEmpty()) armed.remove(id, a);
        }
    }

    @Override
    public boolean onCommand(CommandSender s, Command c, String label, String[] args) {
        if (args.length >= 2 && args[0].equals("count")) {
            Player p = Bukkit.getPlayerExact(args[1]);
            AtomicLong n = p == null ? null : ticks.get(p.getUniqueId());
            s.sendMessage("golemsync count " + args[1] + " " + (n == null ? -1 : n.get()));
            return true;
        }
        if (args.length >= 3 && args[0].equals("arm")) {
            Player p = Bukkit.getPlayerExact(args[1]);
            if (p == null) { s.sendMessage("golemsync: no player " + args[1]); return true; }
            long base = ticks.computeIfAbsent(p.getUniqueId(), k -> new AtomicLong()).get();
            Armed a = new Armed(base);
            try {
                for (String line : Files.readAllLines(Path.of(args[2]))) {
                    int t = line.indexOf('\t');
                    if (t <= 0) continue;
                    a.at.add(new long[]{Long.parseLong(line.substring(0, t))});
                    a.cmds.add(line.substring(t + 1));
                }
            } catch (Exception ex) {
                s.sendMessage("golemsync: cannot read " + args[2] + ": " + ex);
                return true;
            }
            if (!a.at.isEmpty()) armed.put(p.getUniqueId(), a);
            p.sendMessage("golem-sync");
            s.sendMessage("golemsync armed " + args[1] + " base " + base + " steps " + a.at.size());
            return true;
        }
        return false;
    }
}
