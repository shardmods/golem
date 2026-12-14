package golden;

import static golden.GenSim.sc;
import static golden.GenSim.slab;
import static golden.GenSim.stairs;

import net.minecraft.core.Direction;
import net.minecraft.world.effect.MobEffects;
import net.minecraft.world.entity.Relative;
import net.minecraft.world.entity.ai.attributes.AttributeModifier;
import net.minecraft.world.entity.ai.attributes.Attributes;
import net.minecraft.world.level.GameType;
import net.minecraft.world.phys.Vec3;
import net.minecraft.world.level.block.Blocks;
import net.minecraft.world.level.block.state.properties.Half;
import net.minecraft.world.level.block.state.properties.SlabType;

/** The scripted scenarios. Coordinates: floor top at y=64, player starts near the origin. */
final class Scenarios {
   static void register() {
      if (Boolean.getBoolean("golden.fuzzOnly")) {
         // GenFuzz (run.sh): only the seeded fuzz campaign, seeds [fuzzFrom, fuzzFrom + fuzz)
         int from = Integer.getInteger("golden.fuzzFrom", 1000);
         for (int i = 0; i < Integer.getInteger("golden.fuzz", 300); i++) {
            fuzz(from + i);
         }
         return;
      }
      // --- ground movement -------------------------------------------------------------
      sc("flat_walk", 160, w -> {
         w.floor(20);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t < 5) k.keys("");
         else if (t < 30) k.keys("w");
         else if (t < 45) k.keys("wa");
         else if (t < 60) k.keys("d");
         else if (t < 75) k.keys("s");
         else if (t < 85) k.keys("sd");
         else if (t < 95) k.keys("");
         else if (t < 110) k.keys("wc");
         else if (t < 130) k.keys("w");
         else if (t < 140) k.keys("wad");
         else k.keys("ws");
      });

      sc("fall_and_land", 60, w -> {
         w.floor(4);
         w.start(0.3, 70.0, -0.2, 37.5F, 12.0F);
      }, (t, k) -> k.keys(t > 30 ? "w" : ""));

      sc("jump_sprint", 200, w -> {
         w.floor(40);
         w.start(0.5, 64.0, 0.5, -45.0F, 0.0F);
      }, (t, k) -> {
         if (t < 3) k.keys("");
         else if (t < 20) k.keys("w ");
         else if (t < 60) k.keys("wc ");
         else if (t < 70) k.keys("wc");
         else if (t < 72) k.keys("");
         else if (t < 74) k.keys("w");
         else if (t < 76) k.keys("");
         else if (t < 110) k.keys("w"); // double tap sprint
         else if (t < 130) k.keys("w ");
         else if (t < 150) k.keys("wa ");
         else if (t < 170) k.keys(t % 2 == 0 ? "w " : "w");
         else k.keys("s ");
      });

      sc("sneak", 140, w -> {
         w.floor(3);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t < 5) k.keys("^");
         else if (t < 60) k.keys("w^");
         else if (t < 80) k.keys("wa^");
         else if (t < 100) k.keys("wd^");
         else if (t < 110) k.keys("w^c");
         else if (t < 120) k.keys("w");
         else k.keys("ws^");
      });

      sc("turning", 200, w -> {
         w.floor(40);
         w.start(0.5, 64.0, 0.5, 170.0F, 0.0F);
      }, (t, k) -> {
         java.util.Random r = new java.util.Random(1234L + t);
         if (t % 3 != 0) {
            k.turn((r.nextDouble() - 0.4) * 60.0, (r.nextDouble() - 0.5) * 20.0);
         }
         if (t == 50) {
            k.turn(4000.0, 900.0);
         }
         if (t == 120) {
            k.turn(-123456.789, -5000.0);
         }
         k.keys(t < 100 ? "wc" : t < 150 ? "wa " : "wd");
      });

      // --- stepping / shapes -----------------------------------------------------------
      sc("stairs_slabs", 220, w -> {
         w.floor(30);
         for (int i = 0; i < 6; i++) {
            w.set(0, 64 + i, 3 + i, stairs(Direction.SOUTH, Half.BOTTOM));
            for (int j = 0; j < i; j++) {
               w.set(0, 64 + j, 3 + i, Blocks.STONE.defaultBlockState());
            }
         }
         w.fill(-1, 64, 9, 1, 69, 12, Blocks.STONE.defaultBlockState());
         w.fill(3, 64, 2, 3, 64, 12, slab(SlabType.BOTTOM));
         w.fill(4, 64, 2, 4, 64, 12, Blocks.STONE.defaultBlockState());
         w.fill(5, 65, 2, 5, 65, 12, slab(SlabType.BOTTOM));
         w.fill(6, 65, 2, 6, 65, 12, slab(SlabType.TOP));
         w.fill(5, 64, 2, 6, 64, 12, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t < 70) k.keys("w");
         else if (t == 70) {
            k.turn(-600.0, 0.0);
            k.keys("w");
         } else if (t < 150) k.keys("wc");
         else if (t == 150) {
            k.turn(1200.0, 0.0);
            k.keys("w");
         } else k.keys("w ");
      });

      sc("walls_fences", 200, w -> {
         w.floor(20);
         w.fill(-4, 64, 4, 4, 64, 4, Blocks.OAK_FENCE.defaultBlockState());
         w.fill(-4, 64, -4, 4, 64, -4, Blocks.COBBLESTONE_WALL.defaultBlockState());
         w.fill(4, 64, -3, 4, 64, 3, Blocks.GLASS_PANE.defaultBlockState());
         w.set(-4, 64, 0, Blocks.ANVIL.defaultBlockState());
         w.set(-3, 64, 2, Blocks.CAULDRON.defaultBlockState());
         w.set(2, 64, 2, Blocks.CHEST.defaultBlockState());
         w.set(2, 64, -2, Blocks.OAK_FENCE_GATE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 20.0F, 0.0F);
      }, (t, k) -> {
         if (t % 25 == 0) {
            k.turn(700.0, 0.0);
         }
         k.keys(t % 40 < 30 ? "wc " : "wa");
      });

      // --- fluids / climbing -----------------------------------------------------------
      sc("water_pool", 260, w -> {
         w.floor(12);
         w.fill(-12, 60, -12, 12, 62, 12, Blocks.STONE.defaultBlockState());
         w.fill(-3, 61, 3, 3, 63, 9, Blocks.WATER.defaultBlockState());
         w.fill(-3, 60, 3, 3, 60, 9, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 30.0F);
      }, (t, k) -> {
         if (t < 60) k.keys("w");
         else if (t < 90) k.keys("w ");
         else if (t < 130) k.keys("wc");
         else if (t < 150) k.keys("^");
         else if (t < 200) k.keys("w ");
         else k.keys("wc ");
      });

      sc("ladder", 200, w -> {
         w.floor(8);
         w.fill(0, 64, 3, 0, 72, 3, Blocks.STONE.defaultBlockState());
         w.fill(0, 64, 2, 0, 72, 2, Blocks.LADDER.defaultBlockState().setValue(net.minecraft.world.level.block.LadderBlock.FACING, Direction.NORTH));
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t < 80) k.keys("w");
         else if (t < 100) k.keys("^");
         else if (t < 130) k.keys("");
         else if (t < 150) k.keys("w ");
         else k.keys("s");
      });

      // --- special floors --------------------------------------------------------------
      sc("ice_slide", 220, w -> {
         w.floor(40);
         w.fill(-2, 63, 2, 2, 63, 14, Blocks.ICE.defaultBlockState());
         w.fill(-2, 63, 15, 2, 63, 26, Blocks.BLUE_ICE.defaultBlockState());
         w.fill(-2, 63, 27, 2, 63, 34, Blocks.PACKED_ICE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 3.0F, 0.0F);
      }, (t, k) -> k.keys(t < 60 ? "wc" : t < 80 ? "" : t < 140 ? "wc " : t < 160 ? "s" : "wa"));

      sc("slime_bounce", 200, w -> {
         w.floor(10);
         w.fill(-3, 63, -3, 3, 63, 3, Blocks.SLIME_BLOCK.defaultBlockState());
         w.fill(-3, 63, 4, 3, 63, 8, GenSim.block("red_bed"));
         w.start(0.5, 72.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> k.keys(t < 90 ? "" : t < 110 ? "^" : t < 150 ? "w " : "w"));

      sc("bed_bounce", 120, w -> {
         w.floor(10);
         w.fill(-2, 64, -2, 2, 64, 2, GenSim.block("red_bed"));
         w.start(0.5, 70.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> k.keys(t < 70 ? "" : "w "));

      sc("honey", 240, w -> {
         w.floor(12);
         w.fill(-2, 63, 2, 2, 63, 8, Blocks.HONEY_BLOCK.defaultBlockState());
         w.fill(-2, 64, 9, 2, 72, 9, Blocks.HONEY_BLOCK.defaultBlockState());
         w.fill(5, 64, -3, 5, 74, 3, Blocks.HONEY_BLOCK.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 100) {
            k.teleport(1, new Vec3(4.55, 74.0, 0.5), Vec3.ZERO, -90.0F, 0.0F);
         }
         k.keys(t < 60 ? "w" : t < 100 ? "w " : t < 180 ? "w" : "s");
      });

      sc("soul_sand_webs_berries", 260, w -> {
         w.floor(14);
         w.fill(-2, 63, 2, 2, 63, 5, Blocks.SOUL_SAND.defaultBlockState());
         w.fill(-2, 64, 7, 2, 65, 8, Blocks.COBWEB.defaultBlockState());
         w.fill(-2, 64, 10, 2, 64, 11, Blocks.SWEET_BERRY_BUSH.defaultBlockState());
         w.fill(-2, 63, 12, 2, 63, 13, Blocks.MUD.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> k.keys(t < 200 ? (t % 30 < 20 ? "wc" : "wc ") : "s"));

      sc("powder_snow", 240, w -> {
         w.floor(10);
         w.fill(-2, 61, 2, 2, 63, 6, Blocks.POWDER_SNOW.defaultBlockState());
         w.fill(-3, 60, 1, 3, 60, 7, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 120) {
            k.equip(false, true);
            k.teleport(2, new Vec3(0.5, 66.0, 0.5), Vec3.ZERO, 0.0F, 0.0F);
         }
         k.keys(t < 50 ? "w" : t < 90 ? "w " : t < 120 ? "s " : t < 200 ? "w" : "w^");
      });

      sc("lava", 200, w -> {
         w.floor(12);
         w.fill(-12, 60, -12, 12, 62, 12, Blocks.STONE.defaultBlockState());
         w.fill(-3, 62, 3, 3, 63, 9, Blocks.LAVA.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> k.keys(t < 60 ? "w" : t < 100 ? "w " : t < 140 ? "wa" : "w "));

      sc("flowing_water", 260, w -> {
         w.floor(16);
         w.fill(-16, 60, -16, 16, 62, 16, Blocks.STONE.defaultBlockState());
         // a channel with water levels decreasing along +z, then a waterfall
         for (int i = 0; i < 7; i++) {
            w.fill(-1, 64, 2 + i, 1, 64, 2 + i, Blocks.WATER.defaultBlockState().setValue(net.minecraft.world.level.block.LiquidBlock.LEVEL, i));
         }
         w.fill(-2, 64, 1, -2, 64, 9, Blocks.STONE.defaultBlockState());
         w.fill(2, 64, 1, 2, 64, 9, Blocks.STONE.defaultBlockState());
         w.fill(-1, 64, 1, 1, 64, 1, Blocks.STONE.defaultBlockState());
         w.fill(4, 64, 4, 4, 69, 4, Blocks.WATER.defaultBlockState().setValue(net.minecraft.world.level.block.LiquidBlock.LEVEL, 8));
         w.set(4, 70, 4, Blocks.WATER.defaultBlockState());
         w.start(0.5, 65.5, 2.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 120) {
            k.teleport(3, new Vec3(4.5, 68.0, 4.5), Vec3.ZERO, 0.0F, 0.0F);
         }
         k.keys(t < 40 ? "" : t < 80 ? "s" : t < 120 ? "w " : t < 200 ? "" : "wd");
      });

      sc("deep_water_swim", 300, w -> {
         w.fill(-8, 50, -8, 8, 50, 8, Blocks.STONE.defaultBlockState());
         w.fill(-8, 51, -8, 8, 63, 8, Blocks.WATER.defaultBlockState());
         w.fill(-9, 51, -9, -9, 64, 9, Blocks.STONE.defaultBlockState());
         w.fill(9, 51, -9, 9, 64, 9, Blocks.STONE.defaultBlockState());
         w.fill(-9, 51, -9, 9, 64, -9, Blocks.STONE.defaultBlockState());
         w.fill(-9, 51, 9, 9, 64, 9, Blocks.STONE.defaultBlockState());
         w.start(0.5, 62.0, 0.5, 0.0F, 40.0F);
      }, (t, k) -> {
         if (t == 60) k.turn(0.0, -500.0);
         if (t == 140) k.turn(900.0, 300.0);
         if (t == 200) k.effect(MobEffects.DOLPHINS_GRACE, 0);
         k.keys(t < 20 ? "" : t < 120 ? "wc" : t < 160 ? "wc " : t < 240 ? "wc" : "w^");
      });

      sc("bubble_columns", 200, w -> {
         w.fill(-4, 50, -4, 4, 50, 4, Blocks.STONE.defaultBlockState());
         w.fill(-4, 51, -4, 4, 62, 4, Blocks.WATER.defaultBlockState());
         w.fill(0, 51, 0, 0, 62, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(net.minecraft.world.level.block.BubbleColumnBlock.DRAG_DOWN, false));
         w.fill(2, 51, 0, 2, 62, 0, Blocks.BUBBLE_COLUMN.defaultBlockState().setValue(net.minecraft.world.level.block.BubbleColumnBlock.DRAG_DOWN, true));
         w.start(0.5, 53.0, 0.5, -90.0F, 0.0F);
      }, (t, k) -> k.keys(t < 70 ? "" : t < 110 ? "w" : t < 160 ? "" : "w "));

      // --- climbing --------------------------------------------------------------------
      sc("vines_scaffolding", 300, w -> {
         w.floor(10);
         w.fill(0, 64, 3, 0, 70, 3, Blocks.STONE.defaultBlockState());
         w.fill(0, 64, 2, 0, 70, 2, Blocks.VINE.defaultBlockState().setValue(net.minecraft.world.level.block.VineBlock.SOUTH, true));
         w.fill(4, 64, 2, 4, 70, 2, Blocks.SCAFFOLDING.defaultBlockState());
         w.set(5, 70, 2, Blocks.SCAFFOLDING.defaultBlockState().setValue(net.minecraft.world.level.block.ScaffoldingBlock.DISTANCE, 1).setValue(net.minecraft.world.level.block.ScaffoldingBlock.BOTTOM, true));
         w.set(6, 70, 2, Blocks.SCAFFOLDING.defaultBlockState().setValue(net.minecraft.world.level.block.ScaffoldingBlock.DISTANCE, 2).setValue(net.minecraft.world.level.block.ScaffoldingBlock.BOTTOM, true));
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 100) {
            k.teleport(4, new Vec3(4.5, 64.0, 0.5), Vec3.ZERO, 0.0F, 0.0F);
         }
         if (t == 230) {
            k.turn(-600.0, 0.0);
         }
         k.keys(t < 70 ? "w" : t < 100 ? "" : t < 120 ? "w" : t < 190 ? "w " : t < 215 ? "^" : t < 230 ? " " : "w");
      });

      sc("trapdoor_ladder", 160, w -> {
         w.floor(8);
         w.fill(0, 64, 3, 0, 70, 3, Blocks.STONE.defaultBlockState());
         w.fill(0, 64, 2, 0, 66, 2, Blocks.LADDER.defaultBlockState().setValue(net.minecraft.world.level.block.LadderBlock.FACING, Direction.NORTH));
         w.set(0, 67, 2, Blocks.OAK_TRAPDOOR.defaultBlockState().setValue(net.minecraft.world.level.block.TrapDoorBlock.OPEN, true).setValue(net.minecraft.world.level.block.TrapDoorBlock.FACING, Direction.NORTH));
         w.set(0, 68, 2, Blocks.OAK_TRAPDOOR.defaultBlockState().setValue(net.minecraft.world.level.block.TrapDoorBlock.OPEN, true).setValue(net.minecraft.world.level.block.TrapDoorBlock.FACING, Direction.NORTH));
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> k.keys(t < 110 ? "w" : t < 130 ? "w^" : ""));

      // --- edges / squeezing -----------------------------------------------------------
      sc("sneak_edges", 260, w -> {
         w.fill(-2, 63, -2, 2, 63, 2, Blocks.STONE.defaultBlockState());
         w.fill(3, 63, -2, 5, 63, 2, slab(SlabType.BOTTOM));
         w.fill(-2, 60, -8, 8, 60, 8, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 60) k.turn(-600.0, 0.0);
         if (t == 130) k.turn(-600.0, 0.0);
         if (t == 200) k.turn(-300.0, 0.0);
         k.keys(t < 60 ? "w^" : t < 130 ? "wa^" : t < 200 ? "w^" : t < 230 ? "wd^" : "w");
      });

      sc("head_bump_crawl", 240, w -> {
         w.floor(12);
         w.fill(-1, 66, 2, 1, 66, 6, Blocks.STONE.defaultBlockState()); // 2 high tunnel
         w.fill(-1, 65, 7, 1, 65, 10, slab(SlabType.TOP)); // 1.5 high
         w.fill(-2, 64, 2, -2, 66, 10, Blocks.STONE.defaultBlockState());
         w.fill(2, 64, 2, 2, 66, 10, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 150) {
            // a block appears where the player's upper body is: forces crouch / swim pose
            k.setBlock(0, 65, 8, Blocks.STONE.defaultBlockState());
            k.setBlock(0, 65, 9, Blocks.STONE.defaultBlockState());
         }
         k.keys(t < 40 ? "w " : t < 80 ? "w" : t < 150 ? "w^" : t < 200 ? "w" : "wc ");
      });

      sc("auto_jump", 200, w -> {
         w.floor(20);
         w.autoJump = true;
         w.fill(-3, 64, 4, 3, 64, 6, Blocks.STONE.defaultBlockState());
         w.fill(-3, 64, 7, 3, 65, 9, Blocks.STONE.defaultBlockState());
         w.fill(-3, 64, 10, 3, 66, 10, Blocks.STONE.defaultBlockState());
         w.fill(-3, 67, 10, 3, 68, 10, Blocks.STONE.defaultBlockState());
         w.fill(6, 64, -3, 6, 64, 3, slab(SlabType.BOTTOM));
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 120) k.turn(-600.0, 0.0);
         if (t == 160) k.autoJump(false);
         k.keys(t < 100 ? "w" : t < 120 ? "wc" : "w");
      });

      // --- abilities -------------------------------------------------------------------
      sc("creative_fly", 300, w -> {
         w.floor(20);
         w.mode = GameType.CREATIVE;
         w.fill(-2, 64, 6, 2, 68, 6, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         String keys;
         if (t < 5) keys = "";
         else if (t < 7) keys = " ";
         else if (t < 9) keys = "";
         else if (t < 11) keys = " "; // double tap: start flying
         else if (t < 40) keys = "w ";
         else if (t < 70) keys = "wc";
         else if (t < 90) keys = "wc^";
         else if (t < 120) keys = "wa";
         else if (t < 122) keys = " ";
         else if (t < 124) keys = "";
         else if (t < 126) keys = " "; // stop flying
         else if (t < 180) keys = "w";
         else if (t < 182) keys = " ";
         else if (t < 184) keys = "";
         else if (t < 186) keys = " ";
         else if (t < 240) keys = "s ";
         else keys = "^";
         if (t == 200) {
            k.abilities(true, true, true, true, 0.1F, 0.1F);
         }
         k.keys(keys);
      });

      sc("spectator", 120, w -> {
         w.floor(10);
         w.fill(-2, 64, 3, 2, 68, 5, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 20) k.gameMode(GameType.SPECTATOR);
         if (t == 90) k.gameMode(GameType.SURVIVAL);
         k.keys(t < 20 ? "w" : t < 60 ? "wc" : t < 90 ? "w^" : "w");
      });

      sc("gamemode_switch", 120, w -> {
         w.floor(10);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 10) k.gameMode(GameType.CREATIVE);
         if (t == 50) k.gameMode(GameType.ADVENTURE);
         if (t == 80) k.gameMode(GameType.SURVIVAL);
         k.keys(t >= 12 && t < 14 || t >= 16 && t < 18 ? "w " : t < 50 ? "w" : "wc");
      });

      // --- effects / attributes --------------------------------------------------------
      sc("effects", 320, w -> {
         w.floor(40);
         w.fill(-2, 64, 30, 2, 80, 30, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 10) k.effect(MobEffects.JUMP_BOOST, 1);
         if (t == 70) k.removeEffect(MobEffects.JUMP_BOOST);
         if (t == 80) k.effect(MobEffects.LEVITATION, 2);
         if (t == 120) k.removeEffect(MobEffects.LEVITATION);
         if (t == 121) k.effect(MobEffects.SLOW_FALLING, 0);
         if (t == 200) k.removeEffect(MobEffects.SLOW_FALLING);
         if (t == 230) k.effect(MobEffects.BLINDNESS, 0);
         if (t == 270) k.removeEffect(MobEffects.BLINDNESS);
         k.keys(t < 70 ? "wc " : t < 200 ? "w" : "wc");
      });

      sc("attributes", 420, w -> {
         w.floor(40);
         w.fill(-3, 64, 6, 3, 64, 8, Blocks.STONE.defaultBlockState());
         w.fill(-3, 64, 12, 3, 65, 14, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         AttributeModifier.Operation add = AttributeModifier.Operation.ADD_VALUE;
         AttributeModifier.Operation mulBase = AttributeModifier.Operation.ADD_MULTIPLIED_BASE;
         AttributeModifier.Operation mulTotal = AttributeModifier.Operation.ADD_MULTIPLIED_TOTAL;
         if (t == 10) k.attribute(Attributes.MOVEMENT_SPEED, 0.1F, "minecraft:effect.speed", 0.2F * 2, mulTotal);
         if (t == 40) k.attribute(Attributes.MOVEMENT_SPEED, 0.1F, "minecraft:effect.speed", 0.2F, mulTotal, "minecraft:effect.slowness", -0.15F * 3, mulTotal, "minecraft:sprinting", 0.3F, mulTotal, "foo:bar", 0.013, add, "foo:baz", 0.07, mulBase, "a:b", -0.002, add);
         if (t == 80) k.attribute(Attributes.STEP_HEIGHT, 1.25);
         if (t == 130) k.attribute(Attributes.MOVEMENT_SPEED, 0.1F);
         if (t == 131) k.attribute(Attributes.JUMP_STRENGTH, 0.6);
         if (t == 160) k.attribute(Attributes.GRAVITY, 0.04);
         if (t == 200) k.attribute(Attributes.SCALE, 0.5);
         if (t == 240) k.attribute(Attributes.SCALE, 2.0, "x:y", 0.25, mulBase);
         if (t == 280) k.attribute(Attributes.SCALE, 1.0);
         if (t == 281) k.attribute(Attributes.GRAVITY, 0.08);
         if (t == 282) k.attribute(Attributes.SNEAKING_SPEED, 0.75);
         if (t == 320) k.attribute(Attributes.MOVEMENT_EFFICIENCY, 1.0);
         if (t == 340) k.attribute("friction_modifier", 0.25);
         if (t == 360) k.attribute("air_drag_modifier", 3.0);
         if (t == 380) k.attribute("bounciness", 0.8);
         if (t == 150) k.teleport(5, new Vec3(0.5, 64.0, 0.5), Vec3.ZERO, 0.0F, 0.0F);
         if (t == 300) k.teleport(6, new Vec3(0.5, 64.0, 0.5), Vec3.ZERO, 0.0F, 0.0F);
         k.keys(t < 130 ? "wc" : t < 280 ? (t % 20 < 10 ? "w " : "w") : t < 320 ? "w^" : (t % 17 < 9 ? "wc " : "wa"));
      });

      sc("soul_speed_efficiency", 120, w -> {
         w.floor(20);
         w.fill(-2, 63, 2, 2, 63, 12, Blocks.SOUL_SAND.defaultBlockState());
         w.fill(-2, 63, 13, 2, 63, 18, Blocks.HONEY_BLOCK.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 30) k.attribute(Attributes.MOVEMENT_EFFICIENCY, 0.5);
         if (t == 60) k.attribute(Attributes.WATER_MOVEMENT_EFFICIENCY, 0.66);
         k.keys(t % 25 < 20 ? "wc" : "wc ");
      });

      // --- server driven -----------------------------------------------------------------
      sc("teleports", 160, w -> {
         w.floor(30);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 10) k.teleport(11, new Vec3(3.25, 66.0, -2.75), Vec3.ZERO, 90.0F, 10.0F);
         if (t == 30) k.teleport(12, new Vec3(1.0, 0.5, 1.0), new Vec3(0.0, 0.3, 0.0), 45.0F, -20.0F, Relative.X, Relative.Y, Relative.Z, Relative.Y_ROT, Relative.X_ROT, Relative.DELTA_Y);
         if (t == 50) k.teleport(13, new Vec3(0.0, 0.0, 0.0), new Vec3(0.1, 0.0, 0.05), 30.0F, 0.0F, Relative.X, Relative.Y, Relative.Z, Relative.Y_ROT, Relative.X_ROT, Relative.DELTA_X, Relative.DELTA_Y, Relative.DELTA_Z, Relative.ROTATE_DELTA);
         if (t == 70) k.teleport(14, new Vec3(-5.5, 64.0, 5.5), new Vec3(0.0, 0.0, 0.0), 1234.5F, 95.0F);
         if (t == 71) k.teleport(15, new Vec3(-5.5, 64.0, 5.5), new Vec3(0.0, 0.0, 0.0), -725.0F, -95.0F, Relative.Y_ROT);
         if (t == 100) k.teleport(16, new Vec3(0.0, 2.0, 0.0), new Vec3(0.0, 0.0, 0.0), 0.0F, 0.0F, Relative.X, Relative.Y, Relative.Z, Relative.Y_ROT, Relative.X_ROT, Relative.DELTA_X, Relative.DELTA_Z);
         k.keys(t < 60 ? "w" : t < 120 ? "wc " : "wa");
      });

      sc("knockback", 160, w -> {
         w.floor(30);
         w.fill(6, 64, -4, 6, 66, 4, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 10) k.motion(new Vec3(0.4, 0.4, 0.0));
         if (t == 40) k.motion(new Vec3(-0.9, 0.2, 0.3));
         if (t == 70) k.push(new Vec3(1.2, 0.9, -0.4));
         if (t == 110) k.motion(new Vec3(0.0, 2.5, 0.0));
         k.keys(t < 60 ? "" : "wc");
      });

      sc("hunger", 100, w -> {
         w.floor(30);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 30) k.food(6);
         if (t == 60) k.food(7);
         k.keys("wc");
      });

      // --- unloaded chunks / void --------------------------------------------------------
      sc("unloaded_and_void", 220, w -> {
         w.fill(70, 63, -2, 79, 63, 2, Blocks.STONE.defaultBlockState());
         w.start(76.5, 64.0, 0.5, -90.0F, 0.0F);
      }, (t, k) -> {
         if (t == 100) k.teleport(21, new Vec3(0.5, -50.0, 0.5), Vec3.ZERO, 0.0F, 0.0F);
         k.keys(t < 100 ? "wc" : "w");
      });

      sc("build_limit", 80, w -> {
         w.fill(-3, 318, -3, 3, 319, 3, Blocks.STONE.defaultBlockState());
         w.fill(-3, -64, -3, 3, -64, 3, Blocks.STONE.defaultBlockState());
         w.start(0.5, 320.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 40) k.teleport(22, new Vec3(0.5, -62.0, 0.5), Vec3.ZERO, 0.0F, 0.0F);
         k.keys(t % 20 < 10 ? "w " : "s");
      });

      // --- elytra ------------------------------------------------------------------------
      sc("elytra", 260, w -> {
         w.fill(-2, 63, -2, 2, 63, 2, Blocks.STONE.defaultBlockState());
         w.fill(-30, 20, -30, 30, 20, 60, Blocks.STONE.defaultBlockState());
         w.fill(-3, 21, 40, 3, 60, 40, Blocks.STONE.defaultBlockState());
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 2) k.equip(true, false);
         if (t == 30) k.turn(0.0, 200.0);
         if (t == 50) k.turn(40.0, -420.0);
         if (t == 75) k.turn(-333.3, 150.0);
         if (t > 80 && t < 200 && t % 7 == 0) k.turn((t % 3 - 1) * 97.3, (t % 5 - 2) * 61.7);
         k.keys(t < 12 ? "w" : t < 14 ? "w " : t < 20 ? "w" : t < 22 ? "w " : "w");
      });

      // --- item use ----------------------------------------------------------------------
      sc("use_item", 160, w -> {
         w.floor(30);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 20) k.use("shield");
         if (t == 50) k.stopUsing();
         if (t == 70) k.use("apple");
         if (t == 100) k.stopUsing();
         if (t == 120) k.use("bow");
         k.keys(t < 40 ? "wc" : t < 110 ? "wc " : "wa");
      });

      // --- world border / entity colliders ---------------------------------------------
      sc("world_border", 200, w -> {
         w.floor(20);
         w.border(0.5, 0.5, 9.0);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 50) k.turn(-600.0, 0.0);
         if (t == 100) k.turn(-300.0, 0.0);
         if (t == 150) k.turn(-900.0, 0.0);
         k.keys(t % 30 < 22 ? "wc" : "wc ");
      });

      sc("boat_collision", 160, w -> {
         w.floor(20);
         w.boat(0.5, 64.0, 3.5);
         w.boat(2.0, 64.0, 3.0);
         w.boat(-3.5, 64.5625, -2.0);
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 80) k.turn(1100.0, 0.0);
         k.keys(t < 30 ? "w" : t < 60 ? "w " : t < 80 ? "wd" : "wc ");
      });

      // Player overrides that only show while flying: no block speed factor, no climbing.
      sc("creative_special_blocks", 260, w -> {
         w.floor(20);
         w.mode = GameType.CREATIVE;
         w.fill(-2, 63, 2, 2, 63, 6, Blocks.HONEY_BLOCK.defaultBlockState());
         w.fill(-2, 63, 7, 2, 63, 10, Blocks.SOUL_SAND.defaultBlockState());
         w.fill(-2, 64, 12, 2, 66, 12, Blocks.COBWEB.defaultBlockState());
         w.fill(0, 64, 15, 0, 70, 15, Blocks.STONE.defaultBlockState());
         w.fill(0, 64, 14, 0, 70, 14, Blocks.LADDER.defaultBlockState().setValue(net.minecraft.world.level.block.LadderBlock.FACING, Direction.NORTH));
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         String keys;
         if (t < 30) keys = "w"; // walking in creative: honey / soul sand slow down
         else if (t < 32) keys = "w ";
         else if (t < 34) keys = "w";
         else if (t < 36) keys = "w "; // start flying
         else if (t < 60) keys = "w";
         else if (t < 100) keys = "w^"; // fly low over honey, into cobwebs and the ladder
         else if (t < 160) keys = "w";
         else if (t < 162) keys = "w ";
         else if (t < 164) keys = "w";
         else if (t < 166) keys = "w "; // stop flying next to the ladder
         else keys = "w";
         if (t == 120) k.teleport(31, new Vec3(0.5, 64.2, 13.2), Vec3.ZERO, 0.0F, 0.0F);
         if (t == 200) k.teleport(32, new Vec3(0.5, 64.0, 1.5), Vec3.ZERO, 0.0F, 0.0F);
         k.keys(keys);
      });

      // LivingEntity.isVisuallySwimming: FALL_FLYING pose without the flag counts as crawling.
      sc("elytra_low_ceiling", 200, w -> {
         w.fill(-3, 63, -3, 3, 63, 30, Blocks.STONE.defaultBlockState());
         w.fill(-1, 70, -1, 1, 70, 1, Blocks.STONE.defaultBlockState());
         w.fill(-3, 65, 8, 3, 65, 30, Blocks.STONE.defaultBlockState());
         w.start(0.5, 71.0, 0.5, 0.0F, 20.0F);
      }, (t, k) -> {
         if (t == 1) k.equip(true, false);
         k.keys(t < 6 ? "w" : t < 8 ? "w " : t < 12 ? "w" : t < 14 ? "w " : t < 120 ? "w" : "wc");
      });

      sc("scaffolding", 260, w -> {
         w.floor(10);
         w.fill(0, 64, 3, 0, 72, 3, Blocks.SCAFFOLDING.defaultBlockState());
         w.fill(1, 72, 3, 4, 72, 3, GenSim.st("scaffolding[distance=2,bottom=true]"));
         w.start(0.5, 64.0, 0.5, 0.0F, 0.0F);
      }, (t, k) -> {
         if (t == 150) k.turn(-600.0, 0.0);
         k.keys(t < 20 ? "w" : t < 110 ? "w " : t < 130 ? "" : t < 150 ? "^" : t < 200 ? "w" : t < 230 ? "w^" : "^");
      });

      for (int i = 0; i < Integer.getInteger("golden.fuzz", 16); i++) {
         fuzz(i);
      }
   }

   static final String[] FLOORS = {
      "stone", "stone", "stone", "ice", "packed_ice", "blue_ice", "slime_block", "honey_block", "soul_sand", "mud", "dirt_path", "farmland",
      "magma_block", "sand", "glass", "oak_planks", "soul_soil"
   };
   static final String[] FEATURES = {
      "stone", "stone", "cobblestone", "stone_slab", "stone_slab[type=top]", "stone_slab[type=double]", "oak_stairs[facing=north]", "oak_stairs[facing=south]",
      "oak_stairs[facing=east,half=top]", "oak_stairs[facing=west]", "oak_stairs[facing=north,shape=inner_left]", "oak_stairs[facing=east,shape=outer_right]",
      "oak_fence", "oak_fence[north=true,east=true]", "cobblestone_wall", "cobblestone_wall[up=true,north=tall,south=low]", "glass_pane", "glass_pane[north=true,south=true]",
      "iron_bars[east=true,west=true]", "oak_fence_gate", "oak_fence_gate[open=true]", "oak_fence_gate[facing=east,in_wall=true]", "oak_trapdoor", "oak_trapdoor[half=top]",
      "oak_trapdoor[open=true,facing=east]", "oak_door", "oak_door[open=true,facing=west]", "ladder[facing=north]", "ladder[facing=east]", "vine[north=true]", "scaffolding",
      "scaffolding[distance=3,bottom=true]", "cobweb", "sweet_berry_bush[age=2]", "powder_snow", "water", "water[level=3]", "water[level=7]", "water[level=8]", "lava",
      "lava[level=4]", "bubble_column", "bubble_column[drag=false]", "honey_block", "slime_block", "soul_sand", "white_carpet", "snow", "snow[layers=3]", "snow[layers=6]",
      "snow[layers=8]", "lily_pad", "cake", "cake[bites=4]", "red_bed", "red_bed[part=head,facing=east]", "chest", "ender_chest", "anvil", "anvil[facing=east]",
      "cauldron", "water_cauldron[level=2]", "hopper", "hopper[facing=north]", "brewing_stand", "end_rod", "end_rod[facing=east]", "lantern", "lantern[hanging=true]",
      "bamboo", "bamboo[age=1,leaves=large]", "pointed_dripstone", "pointed_dripstone[vertical_direction=down,thickness=frustum]", "cactus", "campfire", "lectern",
      "grindstone", "grindstone[face=wall,facing=east]", "bell", "bell[attachment=ceiling]", "composter", "composter[level=5]", "flower_pot", "skeleton_skull",
      "sea_pickle[pickles=3,waterlogged=false]", "turtle_egg[eggs=3]", "amethyst_cluster", "candle[candles=4]", "enchanting_table", "end_portal_frame", "daylight_detector",
      "stonecutter", "piston[extended=true]", "piston_head", "piston_head[facing=up]", "sticky_piston[extended=true,facing=up]", "chain", "lightning_rod",
      "big_dripleaf", "big_dripleaf[tilt=full]", "small_dripleaf", "azalea", "moss_carpet", "sculk_sensor", "sculk_shrieker", "conduit", "dragon_egg", "heavy_core",
      "decorated_pot", "chorus_plant", "chorus_flower", "cocoa[age=2]", "oak_sign", "oak_wall_hanging_sign", "oak_pressure_plate", "stone_button", "lever", "rail",
      "repeater", "kelp", "seagrass", "oak_slab[waterlogged=true]", "oak_stairs[waterlogged=true,facing=south]", "oak_fence[waterlogged=true]", "light", "barrier",
      "structure_void", "mangrove_roots", "pink_petals", "glow_lichen[down=true]", "sniffer_egg", "dried_ghast", "leaf_litter", "copper_grate", "tinted_glass",
      "oak_leaves", "spawner", "beacon", "farmland", "dirt_path", "soul_campfire", "frogspawn", "tripwire", "nether_portal", "end_portal", "fire",
      "wither_rose", "torch", "redstone_wire", "weeping_vines", "twisting_vines", "cave_vines", "honey_block", "slime_block"
   };

   /** A randomized arena packed with special blocks, driven by random inputs and server events. */
   static void fuzz(final int seed) {
      final boolean[] keys = new boolean[7];
      // theme 8: platform top cells {x, z, topY} to respawn on
      final java.util.List<double[]> tops = new java.util.ArrayList<>();
      final int[] counters = new int[4];
      sc("fuzz_" + seed, Integer.getInteger("golden.fuzzTicks", 300), w -> {
         java.util.Random r = new java.util.Random(0xF022L * 31 + seed);
         int R = 10;
         for (int x = -R; x <= R; x++) {
            for (int z = -R; z <= R; z++) {
               net.minecraft.world.level.block.state.BlockState f = GenSim.st(FLOORS[r.nextInt(FLOORS.length)]);
               w.set(x, 63, z, f != null && r.nextInt(3) == 0 ? f : Blocks.STONE.defaultBlockState());
            }
         }
         w.fill(-R - 1, 62, -R - 1, R + 1, 62, R + 1, Blocks.STONE.defaultBlockState());
         w.fill(-R - 1, 63, -R - 1, R + 1, 67, -R - 1, Blocks.STONE.defaultBlockState());
         w.fill(-R - 1, 63, R + 1, R + 1, 67, R + 1, Blocks.STONE.defaultBlockState());
         w.fill(-R - 1, 63, -R - 1, -R - 1, 67, R + 1, Blocks.GLASS.defaultBlockState());
         w.fill(R + 1, 63, -R - 1, R + 1, 67, R + 1, Blocks.STONE.defaultBlockState());
         for (int x = -R; x <= R; x++) {
            for (int z = -R; z <= R; z++) {
               if (Math.abs(x) <= 1 && Math.abs(z) <= 1) {
                  continue;
               }
               int roll = r.nextInt(100);
               if (roll < 38) {
                  int h = 1 + (r.nextInt(4) == 0 ? r.nextInt(3) : 0);
                  for (int y = 0; y < h; y++) {
                     net.minecraft.world.level.block.state.BlockState s = GenSim.st(FEATURES[r.nextInt(FEATURES.length)]);
                     if (s != null) {
                        w.set(x, 64 + y, z, s);
                     }
                  }
               } else if (roll < 44) {
                  // low ceilings: crouch / crawl spaces and head bumps
                  w.set(x, 65 + r.nextInt(2), z, r.nextBoolean() ? GenSim.slab(SlabType.TOP) : Blocks.STONE.defaultBlockState());
               }
            }
         }
         int theme = theme(seed);
         if (theme >= 4) {
            fuzzTerrain(w, r, theme, R);
         }
         if (theme == 1) {
            // flooded arena: swimming, sprint-swimming, currents around obstacles
            int depth = 1 + r.nextInt(3);
            for (int x = -R; x <= R; x++) {
               for (int z = -R; z <= R; z++) {
                  for (int y = 64; y < 64 + depth; y++) {
                     if (k_isAir(w, x, y, z)) {
                        w.set(x, y, z, r.nextInt(12) == 0 ? GenSim.st("water[level=" + (1 + r.nextInt(7)) + "]") : Blocks.WATER.defaultBlockState());
                     }
                  }
               }
            }
         }
         if (theme == 8) {
            double[] c = fuzzLedges(w, r, R, tops);
            w.start(c[0], c[1], c[2], r.nextFloat() * 360.0F - 180.0F, 0.0F);
         } else if (theme == 2) {
            // a launch pillar for elytra flights (equipped by the script at tick 0)
            w.fill(0, 64, 0, 0, 73, 0, Blocks.STONE.defaultBlockState());
            w.start(0.5, 74.0, 0.5, r.nextFloat() * 360.0F - 180.0F, 0.0F);
         } else {
            w.start(0.5, 64.0, 0.5, r.nextFloat() * 360.0F - 180.0F, 0.0F);
         }
         if (theme == 3) {
            w.mode = GameType.CREATIVE;
         }
         w.autoJump = seed % 5 == 3;
      }, (t, k) -> {
         int theme = theme(seed);
         if (t == 0 && theme == 2) {
            k.equip(true, false);
         }
         java.util.Random r = new java.util.Random(0x5EEDL * 131 + seed * 7919L + t);
         var p = k.rig.player;
         // server events
         if (Math.abs(p.getX()) > 10.6 || Math.abs(p.getZ()) > 10.6 || p.getY() < 60.0 || p.getY() > 90.0 || r.nextInt(150) == 0) {
            // elytra themed arenas respawn high up so glides keep happening
            if (theme == 8) {
               // back onto a random platform top, anywhere on it (near edges and corners too)
               double[] top = tops.get(r.nextInt(tops.size()));
               k.teleport(1000 + t, new Vec3(top[0] + r.nextDouble(), top[2], top[1] + r.nextDouble()), Vec3.ZERO, r.nextFloat() * 360.0F, 0.0F);
            } else {
               double y = theme == 2 && r.nextBoolean() ? 80.0 + r.nextInt(8) : 64.0 + r.nextInt(3);
               k.teleport(1000 + t, new Vec3(r.nextInt(5) - 2 + 0.5, y, r.nextInt(5) - 2 + 0.5), Vec3.ZERO, r.nextFloat() * 360.0F, 0.0F);
            }
         }
         if (theme == 8 && r.nextInt(12) == 0) {
            // knockback-sized horizontal shoves while sneaking near ledges (reaches the diagonal
            // back-off, which sneak-walking speed alone hardly ever does)
            k.motion(new Vec3((r.nextDouble() - 0.5) * 0.7, 0.0, (r.nextDouble() - 0.5) * 0.7));
         }
         if (r.nextInt(60) == 0) {
            k.motion(new Vec3((r.nextDouble() - 0.5) * 1.5, r.nextDouble() * 0.8, (r.nextDouble() - 0.5) * 1.5));
         }
         if (r.nextInt(70) == 0) {
            int which = r.nextInt(6);
            if ((counters[0] & 1 << which) == 0) {
               k.effect(GenSim.T.EFFECTS.get(which), r.nextInt(3));
               counters[0] |= 1 << which;
            } else {
               k.removeEffect(GenSim.T.EFFECTS.get(which));
               counters[0] &= ~(1 << which);
            }
         }
         if (r.nextInt(90) == 0) {
            AttributeModifier.Operation op = AttributeModifier.Operation.values()[r.nextInt(3)];
            if (r.nextBoolean()) {
               k.attribute(Attributes.MOVEMENT_SPEED, 0.1F, "minecraft:effect.speed", 0.2F * (1 + r.nextInt(3)), AttributeModifier.Operation.ADD_MULTIPLIED_TOTAL, "x:fuzz", r.nextDouble() * 0.05, op);
            } else {
               k.attribute(Attributes.MOVEMENT_SPEED, 0.1F);
            }
         }
         if (r.nextInt(160) == 0) {
            k.attribute(Attributes.STEP_HEIGHT, r.nextBoolean() ? 0.6 : 1.0);
         }
         if (r.nextInt(200) == 0) {
            GameType[] modes = {GameType.SURVIVAL, GameType.CREATIVE, GameType.SURVIVAL, GameType.ADVENTURE};
            k.gameMode(modes[r.nextInt(modes.length)]);
         }
         if (r.nextInt(120) == 0) {
            k.equip(theme == 2 || r.nextInt(4) == 0, r.nextBoolean());
         }
         if (r.nextInt(180) == 0) {
            k.autoJump(r.nextBoolean());
         }
         if (r.nextInt(250) == 0) {
            k.food(r.nextBoolean() ? 20 : 5);
         }
         // mouse
         if (r.nextInt(2) == 0) {
            double yaw = r.nextInt(12) == 0 ? (r.nextDouble() - 0.5) * 2400.0 : (r.nextDouble() - 0.5) * 160.0;
            double pitch = r.nextInt(6) == 0 ? (r.nextDouble() - 0.5) * 300.0 : 0.0;
            k.turn(yaw, pitch);
         }
         // keys: persistent with random toggles
         double[] toggle = {0.06, 0.05, 0.05, 0.05, 0.12, 0.02, 0.06};
         if (theme == 4) {
            toggle[5] = 0.09; // terraces: sneaking towards ledges
         } else if (theme == 5) {
            toggle[4] = 0.2; // climbing: jump off / onto ladders and vines
         } else if (theme == 7) {
            toggle[6] = 0.12; // slippery floors: sprint and sprint-jump
         } else if (theme == 8) {
            // ledges: sneaking most of the time, frequent diagonal / strafe changes
            toggle[2] = 0.1;
            toggle[3] = 0.1;
            toggle[4] = 0.04;
            toggle[5] = 0.03;
            if (t == 0) {
               keys[5] = true;
            }
         }
         if (t == 0) {
            keys[0] = true;
         }
         for (int i = 0; i < 7; i++) {
            if (r.nextDouble() < toggle[i]) {
               keys[i] = !keys[i];
            }
         }
         if (!keys[0] && r.nextInt(4) == 0) {
            keys[0] = true;
         }
         if (keys[1] && r.nextInt(3) == 0) {
            keys[1] = false;
         }
         if (keys[5] && r.nextInt(theme == 4 || theme == 8 ? 40 : 12) == 0) {
            keys[5] = false;
         }
         k.f = keys[0];
         k.b = keys[1];
         k.l = keys[2];
         k.r = keys[3];
         k.jump = keys[4];
         k.shift = keys[5];
         k.sprint = keys[6];
      });
   }

   /**
    * Arena theme of a fuzz seed. Seeds below 1000 (the 16 in traces.bin) keep the original four
    * themes (0 plain, 1 flooded, 2 elytra, 3 creative); the checked-in campaign (fuzz.bin.gz, seeds
    * 1000+) adds 4 terraces, 5 climbables, 6 pools and hazards, 7 slippery floors, 8 small
    * platforms to sneak around (edge and corner back-off).
    */
   static int theme(final int seed) {
      return seed < 1000 ? seed % 4 : seed % 9;
   }

   static final String[] TERRACE_TOPS = {
      "stone", "stone", "oak_planks", "stone_slab", "stone_slab[type=top]", "glass", "ice", "slime_block", "honey_block", "soul_sand",
      "oak_stairs[facing=north]", "oak_stairs[facing=east]", "oak_stairs[facing=south,half=top]", "white_carpet", "snow[layers=4]", "mud"
   };
   static final String[] CLIMB = {
      "ladder", "ladder", "vine", "scaffolding", "twisting_vines_plant", "weeping_vines_plant", "cave_vines_plant", "oak_trapdoor_ladder"
   };
   static final String[] HAZARDS = {
      "cobweb", "powder_snow", "honey_block", "sweet_berry_bush[age=3]", "soul_sand", "slime_block", "bubble_column", "bubble_column[drag=false]",
      "water[level=2]", "lava[level=2]", "scaffolding", "big_dripleaf"
   };
   static final String[] SLIPPERY = {"ice", "packed_ice", "blue_ice", "slime_block", "honey_block", "soul_sand", "stone"};

   /** Extra terrain of the themes 4..7 (all blocks placed with the game's own setBlock). */
   static void fuzzTerrain(final GenSim.W w, final java.util.Random r, final int theme, final int R) {
      if (theme == 4) {
         // raised platforms with ledges 1-4 blocks high and a varied top layer
         int n = 4 + r.nextInt(5);
         for (int i = 0; i < n; i++) {
            int x0 = -R + r.nextInt(2 * R - 2), z0 = -R + r.nextInt(2 * R - 2);
            int x1 = Math.min(R, x0 + 1 + r.nextInt(5)), z1 = Math.min(R, z0 + 1 + r.nextInt(5));
            int h = 1 + r.nextInt(4);
            net.minecraft.world.level.block.state.BlockState top = GenSim.st(TERRACE_TOPS[r.nextInt(TERRACE_TOPS.length)]);
            for (int x = x0; x <= x1; x++) {
               for (int z = z0; z <= z1; z++) {
                  if (Math.abs(x) <= 1 && Math.abs(z) <= 1) {
                     continue;
                  }
                  for (int y = 64; y < 64 + h - 1; y++) {
                     w.set(x, y, z, Blocks.STONE.defaultBlockState());
                  }
                  w.set(x, 64 + h - 1, z, top != null ? top : Blocks.STONE.defaultBlockState());
                  for (int y = 64 + h; y < 68; y++) {
                     if (!k_isAir(w, x, y, z)) {
                        w.set(x, y, z, Blocks.AIR.defaultBlockState());
                     }
                  }
               }
            }
         }
      } else if (theme == 5) {
         // climbable columns against stone pillars, 2-7 blocks tall
         int n = 5 + r.nextInt(6);
         for (int i = 0; i < n; i++) {
            int x = -R + 1 + r.nextInt(2 * R - 1), z = -R + 1 + r.nextInt(2 * R - 2);
            if (Math.abs(x) <= 2 && Math.abs(z) <= 2) {
               continue;
            }
            int h = 2 + r.nextInt(6);
            String kind = CLIMB[r.nextInt(CLIMB.length)];
            for (int y = 64; y < 64 + h; y++) {
               w.set(x, y, z, Blocks.STONE.defaultBlockState());
               net.minecraft.world.level.block.state.BlockState c = switch (kind) {
                  case "ladder" -> GenSim.st("ladder[facing=south]");
                  case "vine" -> GenSim.st("vine[north=true]");
                  case "oak_trapdoor_ladder" -> y == 64 + h - 1 ? GenSim.st("oak_trapdoor[open=true,facing=south]") : GenSim.st("ladder[facing=south]");
                  default -> GenSim.st(kind);
               };
               if (c != null) {
                  w.set(x, y, z + 1, c);
               }
            }
            if (r.nextBoolean()) {
               // a landing on top
               w.set(x, 64 + h, z, GenSim.slab(SlabType.BOTTOM));
            }
         }
      } else if (theme == 6) {
         // sunken pools (water 2 deep, lava 1 deep) and hazard patches
         int n = 3 + r.nextInt(4);
         for (int i = 0; i < n; i++) {
            int x0 = -R + r.nextInt(2 * R - 2), z0 = -R + r.nextInt(2 * R - 2);
            int x1 = Math.min(R, x0 + 1 + r.nextInt(4)), z1 = Math.min(R, z0 + 1 + r.nextInt(4));
            boolean lava = r.nextInt(3) == 0;
            for (int x = x0; x <= x1; x++) {
               for (int z = z0; z <= z1; z++) {
                  if (Math.abs(x) <= 1 && Math.abs(z) <= 1) {
                     continue;
                  }
                  w.set(x, 63, z, lava ? Blocks.LAVA.defaultBlockState() : Blocks.WATER.defaultBlockState());
                  if (!lava && k_isAir(w, x, 64, z)) {
                     w.set(x, 64, z, Blocks.WATER.defaultBlockState());
                  }
               }
            }
         }
         int m = 6 + r.nextInt(8);
         for (int i = 0; i < m; i++) {
            int x0 = -R + r.nextInt(2 * R - 1), z0 = -R + r.nextInt(2 * R - 1);
            net.minecraft.world.level.block.state.BlockState s = GenSim.st(HAZARDS[r.nextInt(HAZARDS.length)]);
            int h = r.nextInt(3) == 0 ? 2 : 1;
            for (int x = x0; x <= Math.min(R, x0 + r.nextInt(3)); x++) {
               for (int z = z0; z <= Math.min(R, z0 + r.nextInt(3)); z++) {
                  if (Math.abs(x) <= 1 && Math.abs(z) <= 1 || s == null) {
                     continue;
                  }
                  for (int y = 64; y < 64 + h; y++) {
                     w.set(x, y, z, s);
                  }
               }
            }
         }
      } else if (theme == 7) {
         // slippery / bouncy floor almost everywhere, plus ramps of slabs and stairs
         for (int x = -R; x <= R; x++) {
            for (int z = -R; z <= R; z++) {
               if (r.nextInt(4) != 0) {
                  w.set(x, 63, z, GenSim.st(SLIPPERY[r.nextInt(SLIPPERY.length)]));
               }
            }
         }
         int n = 3 + r.nextInt(4);
         for (int i = 0; i < n; i++) {
            int x = -R + r.nextInt(2 * R - 4), z = -R + r.nextInt(2 * R + 1);
            for (int j = 0; j < 4; j++) {
               if (Math.abs(x + j) <= 1 && Math.abs(z) <= 1) {
                  continue;
               }
               w.set(x + j, 64, z, j % 2 == 0 ? GenSim.slab(SlabType.BOTTOM) : GenSim.stairs(Direction.WEST, Half.BOTTOM));
               if (j >= 2) {
                  w.set(x + j, 65, z, j == 2 ? GenSim.slab(SlabType.BOTTOM) : GenSim.stairs(Direction.WEST, Half.BOTTOM));
               }
            }
         }
      }
   }

   static final String[] LEDGE_TOPS = {
      "stone", "stone", "stone", "stone_slab", "stone_slab[type=top]", "oak_planks", "glass", "ice", "blue_ice", "packed_ice", "slime_block", "honey_block", "soul_sand",
      "white_carpet", "snow[layers=2]", "oak_stairs[facing=north]", "oak_stairs[facing=west,half=top]", "oak_fence", "cobblestone_wall", "hopper", "mud"
   };

   /**
    * Theme 8: 8-15 small platforms (up to 4x4, 1-3 high) plus one under the start. Platforms are
    * ragged (cells left out at random: L-shapes, diagonal checkerboards), which is the only terrain
    * where Player.maybeBackOffFromEdge's diagonal loop matters. Returns the start position; adds
    * every top cell to {@code tops} (top height from the real collision shape).
    */
   static double[] fuzzLedges(final GenSim.W w, final java.util.Random r, final int R, final java.util.List<double[]> tops) {
      int n = 8 + r.nextInt(8);
      double[] start = null;
      for (int i = 0; i <= n; i++) {
         int x0, z0, x1, z1;
         if (i == 0) {
            x0 = -1 + r.nextInt(2);
            z0 = -1 + r.nextInt(2);
            x1 = x0 + r.nextInt(2);
            z1 = z0 + r.nextInt(2);
         } else {
            x0 = -R + r.nextInt(2 * R - 1);
            z0 = -R + r.nextInt(2 * R - 1);
            x1 = Math.min(R, x0 + r.nextInt(4));
            z1 = Math.min(R, z0 + r.nextInt(4));
         }
         int h = 1 + r.nextInt(3);
         net.minecraft.world.level.block.state.BlockState top = GenSim.st(LEDGE_TOPS[r.nextInt(LEDGE_TOPS.length)]);
         if (top == null) {
            top = Blocks.STONE.defaultBlockState();
         }
         boolean ragged = i > 0 && r.nextInt(3) != 0;
         // a 1-block moat around the platform so every edge is a real drop
         for (int x = x0 - 1; x <= x1 + 1; x++) {
            for (int z = z0 - 1; z <= z1 + 1; z++) {
               boolean inside = x >= x0 && x <= x1 && z >= z0 && z <= z1 && !(ragged && r.nextInt(10) < 4);
               if (Math.abs(x) > R || Math.abs(z) > R) {
                  continue;
               }
               for (int y = 64; y < 68; y++) {
                  net.minecraft.world.level.block.state.BlockState s = !inside ? Blocks.AIR.defaultBlockState()
                     : y < 64 + h - 1 ? Blocks.STONE.defaultBlockState() : y == 64 + h - 1 ? top : Blocks.AIR.defaultBlockState();
                  if (i > 0 && !inside && Math.abs(x) <= 1 && Math.abs(z) <= 1) {
                     continue; // keep the start platform intact
                  }
                  if (i > 0 && inside && Math.abs(x) <= 2 && Math.abs(z) <= 2) {
                     continue;
                  }
                  if (!s.isAir() || !k_isAir(w, x, y, z)) {
                     w.set(x, y, z, s);
                  }
               }
            }
         }
         for (int x = x0; x <= x1; x++) {
            for (int z = z0; z <= z1; z++) {
               net.minecraft.core.BlockPos tp = new net.minecraft.core.BlockPos(x, 64 + h - 1, z);
               if (w.rig.level.getBlockState(tp).isAir()) {
                  continue;
               }
               net.minecraft.world.phys.shapes.VoxelShape shape = w.rig.level.getBlockState(tp).getCollisionShape(w.rig.level, tp);
               double topY = 64 + h - 1 + (shape.isEmpty() ? 0.0 : Math.min(1.0, shape.max(Direction.Axis.Y)));
               tops.add(new double[]{x, z, topY});
               if (i == 0 && start == null) {
                  start = new double[]{(x0 + x1 + 1) / 2.0, topY, (z0 + z1 + 1) / 2.0};
               }
            }
         }
      }
      return start;
   }

   /** Whether the scenario world has air at the position (so fills do not overwrite features). */
   static boolean k_isAir(final GenSim.W w, final int x, final int y, final int z) {
      return w.rig.getBlock(x, y, z).isAir();
   }
}
