package egolden.ticks;

import golden.Rig;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.io.PrintWriter;
import java.util.ArrayList;
import java.util.HexFormat;
import java.util.List;
import java.util.function.Function;
import net.minecraft.core.BlockPos;
import net.minecraft.network.ProtocolInfo;
import net.minecraft.network.RegistryFriendlyByteBuf;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.Packet;
import net.minecraft.network.protocol.game.ClientGamePacketListener;
import net.minecraft.network.protocol.game.ClientboundAddEntityPacket;
import net.minecraft.network.protocol.game.ClientboundSetEntityDataPacket;
import net.minecraft.network.protocol.game.GameProtocols;
import net.minecraft.network.syncher.SynchedEntityData;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.EntitySpawnReason;
import net.minecraft.world.entity.EntityType;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.Vec3;

/**
 * The entity tick golden harness (see GenEntityTicks and crates/client/src/entities/golden.rs).
 *
 * A case is a small world (blocks), server packets (frames) handed to the real
 * ClientPacketListener before given ticks, and a number of ClientLevel.tickEntities() calls.
 * Entities are spawned the way a server shows them to a client: a template entity is configured
 * in Java, then its ClientboundAddEntityPacket and ClientboundSetEntityDataPacket are encoded with
 * the real codec, written to the data file and handled by the real listener, so the client entity
 * goes through recreateFromPacket exactly as golem's does. After every tick each spawned entity's
 * state is written: position, delta movement, rotation, bounding box, onGround, removed, plus an
 * optional class-specific "extra" string.
 *
 * File format (one case after another, all doubles/floats as raw bits in hex):
 *   case NAME TICKS
 *   block X Y Z STATE_ID
 *   frame TICK HEX            (a clientbound play frame: varint packet id + body; handled before tick TICK)
 *   e TICK ID X Y Z DX DY DZ YROT XROT MINX MINY MINZ MAXX MAXY MAXZ ONGROUND [EXTRA]
 *   e TICK ID gone            (ClientLevel.getEntity(ID) == null)
 *   end
 */
public final class Cases {
   /** Chunks loaded and ticking in every case: blocks -32..31 on x and z. */
   public static final int CHUNK_MIN = -2, CHUNK_MAX = 1;
   /** The local player waits out of the way, on a stone block. */
   public static final double PX = -24.5, PY = 100.0, PZ = -24.5;

   final Rig rig;
   final PrintWriter out;
   final ProtocolInfo<ClientGamePacketListener> protocol;
   private int nextId = 100;
   private final List<BlockPos> placed = new ArrayList<>();
   private final List<int[]> spawned = new ArrayList<>();
   private final List<Object[]> frames = new ArrayList<>();
   private final List<Function<Entity, String>> extras = new ArrayList<>();
   private final List<Object[]> directBlocks = new ArrayList<>();
   private final StringBuilder setup = new StringBuilder();
   private String name;
   private int ticks;

   @SuppressWarnings("unchecked")
   Cases(final Rig rig, final PrintWriter out) {
      this.rig = rig;
      this.out = out;
      this.protocol = (ProtocolInfo<ClientGamePacketListener>)(Object)GameProtocols.CLIENTBOUND_TEMPLATE.bind(RegistryFriendlyByteBuf.decorator(Rig.REGISTRIES));
   }

   public Rig rig() {
      return this.rig;
   }

   /** Starts a case: TICKS calls of ClientLevel.tickEntities(). */
   public void begin(final String name, final int ticks) {
      if (this.name != null) {
         throw new IllegalStateException("case " + this.name + " not run");
      }
      this.name = name;
      this.ticks = ticks;
   }

   /** Sets a block (also on golem's side). */
   public void block(final int x, final int y, final int z, final BlockState state) {
      this.rig.setBlock(x, y, z, state);
      this.placed.add(new BlockPos(x, y, z));
      this.setup.append(String.format("block %d %d %d %d%n", x, y, z, Block.getId(state)));
   }

   /** Fills a box of blocks. */
   public void fill(final int x0, final int y0, final int z0, final int x1, final int y1, final int z1, final BlockState state) {
      for (int x = x0; x <= x1; x++) {
         for (int y = y0; y <= y1; y++) {
            for (int z = z0; z <= z1; z++) {
               this.block(x, y, z, state);
            }
         }
      }
   }

   /** A template entity of EntityTypes.FIELD (not in the level) with the next free id. */
   public Entity create(final String typeField) throws Exception {
      Entity e = entityType(typeField).create(this.rig.level, EntitySpawnReason.LOAD);
      e.setId(this.nextId++);
      return e;
   }

   /** Shows the template to the client before tick 0 (see {@link #spawn(int, Entity, int)}). */
   public void spawn(final Entity template) {
      this.spawn(0, template, 0);
   }

   /**
    * Shows the template to the client before tick TICK: ClientboundAddEntityPacket (position,
    * rotation, head rotation, delta movement, the packet's DATA) and, when its synched data differs
    * from the defaults, ClientboundSetEntityDataPacket. Its state is reported from then on.
    */
   public void spawn(final int tick, final Entity template, final int data) {
      this.frame(tick, new ClientboundAddEntityPacket(template.getId(), template.getUUID(), template.getX(), template.getY(), template.getZ(),
         template.getXRot(), template.getYRot(), template.getType(), data, template.getDeltaMovement(), template.getYHeadRot()));
      List<SynchedEntityData.DataValue<?>> values = template.getEntityData().getNonDefaultValues();
      if (values != null) {
         this.frame(tick, new ClientboundSetEntityDataPacket(template.getId(), values));
      }
      this.spawned.add(new int[]{template.getId()});
      this.extras.add(null);
   }

   /** As {@link #spawn(int, Entity, int)} with a class-specific extra column (the client entity). */
   public void spawn(final int tick, final Entity template, final int data, final Function<Entity, String> extra) {
      this.spawn(tick, template, data);
      this.extras.set(this.extras.size() - 1, extra);
   }

   /**
    * A block change before tick TICK: golem gets it as a ClientboundBlockUpdatePacket frame; the
    * rig sets the block directly (its listener cannot handle block updates without a full level
    * renderer), which is what the client's level holds afterwards.
    */
   public void blockAt(final int tick, final int x, final int y, final int z, final BlockState state) {
      this.frame(tick, new net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket(new BlockPos(x, y, z), state));
      this.directBlocks.add(new Object[]{tick, new BlockPos(x, y, z), state});
      this.placed.add(new BlockPos(x, y, z));
   }

   /** Any clientbound play packet, handled before tick TICK. */
   public void frame(final int tick, final Packet<? super ClientGamePacketListener> packet) {
      ByteBuf buf = Unpooled.buffer();
      @SuppressWarnings("unchecked")
      StreamCodec<ByteBuf, Packet<? super ClientGamePacketListener>> codec = (StreamCodec<ByteBuf, Packet<? super ClientGamePacketListener>>)(Object)this.protocol.codec();
      codec.encode(buf, packet);
      byte[] bytes = new byte[buf.readableBytes()];
      buf.readBytes(bytes);
      this.frames.add(new Object[]{tick, bytes});
      this.setup.append(String.format("frame %d %s%n", tick, HexFormat.of().formatHex(bytes)));
   }

   /** Runs the case and resets the world for the next one. */
   public void run() throws Exception {
      this.out.printf("case %s %d%n", this.name, this.ticks);
      this.out.print(this.setup);
      this.setup.setLength(0);
      for (int t = 0; t < this.ticks; t++) {
         for (Object[] f : this.frames) {
            if ((Integer)f[0] == t && !this.isDirectBlock((byte[])f[1])) {
               this.handle((byte[])f[1]);
            }
         }
         for (Object[] b : this.directBlocks) {
            if ((Integer)b[0] == t) {
               BlockPos p = (BlockPos)b[1];
               this.rig.setBlock(p.getX(), p.getY(), p.getZ(), (BlockState)b[2]);
            }
         }
         this.rig.level.tickEntities();
         for (int i = 0; i < this.spawned.size(); i++) {
            int id = this.spawned.get(i)[0];
            if (!this.isShown(id, t)) {
               continue;
            }
            Entity e = this.rig.level.getEntity(id);
            if (e == null) {
               this.out.printf("e %d %d gone%n", t, id);
               continue;
            }
            Vec3 d = e.getDeltaMovement();
            AABB bb = e.getBoundingBox();
            Function<Entity, String> extra = this.extras.get(i);
            this.out.printf("e %d %d %s %s %s %s %s %s %08x %08x %s %s %s %s %s %s %b%s%n", t, id, h(e.getX()), h(e.getY()), h(e.getZ()), h(d.x), h(d.y), h(d.z),
               Float.floatToRawIntBits(e.getYRot()), Float.floatToRawIntBits(e.getXRot()), h(bb.minX), h(bb.minY), h(bb.minZ), h(bb.maxX), h(bb.maxY), h(bb.maxZ),
               e.onGround(), extra == null ? "" : " " + extra.apply(e));
         }
      }
      this.out.println("end");
      // reset: entities out, blocks back to air
      for (int[] s : this.spawned) {
         if (this.rig.level.getEntity(s[0]) != null) {
            this.rig.level.removeEntity(s[0], Entity.RemovalReason.DISCARDED);
         }
      }
      for (BlockPos p : this.placed) {
         this.rig.setBlock(p.getX(), p.getY(), p.getZ(), Blocks.AIR.defaultBlockState());
      }
      this.placed.clear();
      this.spawned.clear();
      this.frames.clear();
      this.extras.clear();
      this.directBlocks.clear();
      this.name = null;
   }

   private boolean isShown(final int id, final int tick) {
      // reported from the tick its add packet was handled
      for (Object[] f : this.frames) {
         byte[] b = (byte[])f[1];
         if ((Integer)f[0] <= tick && addEntityId(b) == id) {
            return true;
         }
      }
      return false;
   }

   private boolean isDirectBlock(final byte[] frame) {
      ByteBuf buf = Unpooled.wrappedBuffer(frame);
      @SuppressWarnings("unchecked")
      Packet<?> p = ((StreamCodec<ByteBuf, Packet<?>>)(Object)this.protocol.codec()).decode(buf);
      return p instanceof net.minecraft.network.protocol.game.ClientboundBlockUpdatePacket;
   }

   private int addEntityId(final byte[] frame) {
      ByteBuf buf = Unpooled.wrappedBuffer(frame);
      @SuppressWarnings("unchecked")
      Packet<?> p = ((StreamCodec<ByteBuf, Packet<?>>)(Object)this.protocol.codec()).decode(buf);
      return p instanceof ClientboundAddEntityPacket a ? a.getId() : Integer.MIN_VALUE;
   }

   private void handle(final byte[] frame) {
      ByteBuf buf = Unpooled.wrappedBuffer(frame);
      @SuppressWarnings("unchecked")
      Packet<ClientGamePacketListener> p = ((StreamCodec<ByteBuf, Packet<ClientGamePacketListener>>)(Object)this.protocol.codec()).decode(buf);
      p.handle(this.rig.listener);
   }

   static String h(final double d) {
      return String.format("%016x", Double.doubleToRawLongBits(d));
   }

   public static EntityType<?> entityType(final String field) throws Exception {
      for (String cls : new String[]{"net.minecraft.world.entity.EntityTypes", "net.minecraft.world.entity.EntityType"}) {
         try {
            return (EntityType<?>)Class.forName(cls).getField(field).get(null);
         } catch (ClassNotFoundException | NoSuchFieldException e) {
         }
      }
      throw new IllegalStateException("no entity type " + field);
   }
}
