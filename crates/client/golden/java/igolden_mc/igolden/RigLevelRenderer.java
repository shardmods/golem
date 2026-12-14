package igolden;

import net.minecraft.client.renderer.LevelRenderer;
import net.minecraft.world.level.ChunkPos;

/** 26.1.2: the light goldens' level renderer (handleLevelChunkWithLight's queued task calls it). */
public class RigLevelRenderer extends LevelRenderer {
   private RigLevelRenderer() {
      super(null, null, null, null, null, null);
   }

   @Override
   public void onChunkReadyToRender(final ChunkPos pos) {
   }
}
