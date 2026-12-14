import it.unimi.dsi.fastutil.doubles.DoubleList;
import java.lang.reflect.Field;
import java.util.List;
import net.minecraft.SharedConstants;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.level.EmptyBlockGetter;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.phys.AABB;
import net.minecraft.world.phys.shapes.*;

public final class ShapeDebug {
   static void dump(String name, VoxelShape s) throws Exception {
      Field f = VoxelShape.class.getDeclaredField("shape");
      f.setAccessible(true);
      DiscreteVoxelShape d = (DiscreteVoxelShape)f.get(s);
      System.out.println(name + " " + s.getClass().getSimpleName() + " " + d.getXSize() + "x" + d.getYSize() + "x" + d.getZSize());
      for (Direction.Axis ax : Direction.Axis.values()) {
         DoubleList c = s.getCoords(ax);
         StringBuilder sb = new StringBuilder("  " + ax + " " + c.getClass().getSimpleName() + ":");
         for (int i = 0; i < c.size(); i++) sb.append(' ').append(c.getDouble(i));
         System.out.println(sb);
      }
   }
   public static void main(String[] a) throws Exception {
      SharedConstants.tryDetectVersion();
      Bootstrap.bootStrap();
      for (BlockState state : Block.BLOCK_STATE_REGISTRY) {
         String n = state.toString();
         if (n.contains("piston_head}[facing=up,short=false,type=normal]") || n.contains("minecraft:anvil}[facing=west]")) {
            VoxelShape s = state.getCollisionShape(EmptyBlockGetter.INSTANCE, BlockPos.ZERO);
            dump(n, s);
            VoxelShape r = Shapes.empty();
            for (AABB b : s.toAabbs()) r = Shapes.joinUnoptimized(r, Shapes.create(b), BooleanOp.OR);
            dump("rebuilt", r);
         }
      }
   }
}
