import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.gson.JsonPrimitive;
import com.mojang.brigadier.CommandDispatcher;
import com.mojang.brigadier.ParseResults;
import com.mojang.brigadier.arguments.ArgumentType;
import com.mojang.brigadier.arguments.BoolArgumentType;
import com.mojang.brigadier.arguments.DoubleArgumentType;
import com.mojang.brigadier.arguments.FloatArgumentType;
import com.mojang.brigadier.arguments.IntegerArgumentType;
import com.mojang.brigadier.arguments.LongArgumentType;
import com.mojang.brigadier.arguments.StringArgumentType;
import com.mojang.brigadier.builder.LiteralArgumentBuilder;
import com.mojang.brigadier.builder.RequiredArgumentBuilder;
import com.mojang.brigadier.tree.ArgumentCommandNode;
import com.mojang.brigadier.tree.CommandNode;
import com.mojang.brigadier.tree.LiteralCommandNode;
import io.netty.buffer.ByteBuf;
import io.netty.buffer.Unpooled;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyFactory;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.PrivateKey;
import java.security.PublicKey;
import java.security.Signature;
import java.security.spec.PKCS8EncodedKeySpec;
import java.security.spec.X509EncodedKeySpec;
import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Base64;
import java.util.BitSet;
import java.util.HashMap;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Random;
import java.util.UUID;
import net.minecraft.commands.arguments.ArgumentSignatures;
import net.minecraft.commands.arguments.MessageArgument;
import net.minecraft.network.FriendlyByteBuf;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.FilterMask;
import net.minecraft.network.chat.LastSeenMessages;
import net.minecraft.network.chat.LastSeenMessagesTracker;
import net.minecraft.network.chat.LastSeenMessagesValidator;
import net.minecraft.network.chat.MessageSignature;
import net.minecraft.network.chat.MessageSignatureCache;
import net.minecraft.network.chat.PlayerChatMessage;
import net.minecraft.network.chat.RemoteChatSession;
import net.minecraft.network.chat.SignableCommand;
import net.minecraft.network.chat.SignedMessageBody;
import net.minecraft.network.chat.SignedMessageChain;
import net.minecraft.network.chat.SignedMessageLink;
import net.minecraft.network.chat.SignedMessageValidator;
import net.minecraft.network.codec.StreamCodec;
import net.minecraft.network.protocol.game.ServerboundChatAckPacket;
import net.minecraft.network.protocol.game.ServerboundChatCommandPacket;
import net.minecraft.network.protocol.game.ServerboundChatCommandSignedPacket;
import net.minecraft.network.protocol.game.ServerboundChatPacket;
import net.minecraft.network.protocol.game.ServerboundChatSessionUpdatePacket;
import net.minecraft.server.permissions.PermissionSet;
import net.minecraft.server.permissions.PermissionSetSupplier;
import net.minecraft.util.Crypt;
import net.minecraft.util.SignatureValidator;
import net.minecraft.util.Signer;
import net.minecraft.world.entity.player.ProfilePublicKey;

/**
 * Golden-vector generator for crates/auth. Drives the REAL game classes (SignedMessageChain,
 * LastSeenMessagesTracker, MessageSignatureCache, SignedMessageValidator, LastSeenMessagesValidator,
 * ProfilePublicKey, SignableCommand/ArgumentSignatures, brigadier, the serverbound chat packet codecs)
 * with locally generated RSA keys and dumps inputs + outputs as JSON.
 *
 * Only the few lines of glue that live in client-only classes (ClientPacketListener.sendChat /
 * sendCommand / handlePlayerChat / markMessageAsProcessed, ChatListener.showMessageToPlayer,
 * ChatTrustLevel.evaluate) are transcribed here, marked "GLUE". Every client output is additionally fed
 * through the real server-side validators (LastSeenMessagesValidator + SignedMessageChain.Decoder), so a
 * transcription slip that desyncs client and server makes this harness fail.
 *
 * usage: Golden <version> <out.json> <keys.json>
 */
public class Golden {
   static final Gson GSON = new GsonBuilder().disableHtmlEscaping().serializeNulls().create();
   static String ver;
   static boolean hasFriendOnly;

   public static void main(String[] args) throws Exception {
      ver = args[0];
      hasFriendOnly = !ver.startsWith("26.1");
      Path out = Path.of(args[1]);
      Path keyFile = Path.of(args[2]);
      Keys keys = Keys.loadOrCreate(keyFile);
      net.minecraft.SharedConstants.tryDetectVersion();
      net.minecraft.server.Bootstrap.bootStrap();

      JsonObject root = new JsonObject();
      root.addProperty("version", ver);
      root.add("keys", keysSection(keys));
      root.add("chain", chainSection(keys));
      root.add("tracker", trackerSection());
      root.add("cache", cacheSection());
      root.add("commands", commandsSection(keys));
      root.add("authlib", authlibSection());
      JsonArray sims = new JsonArray();
      sims.add(new Sim(keys, "enforced", 1001L, true, true, 450).run());
      sims.add(new Sim(keys, "not_enforced", 1002L, false, true, 250).run());
      sims.add(new Sim(keys, "offline_unsigned", 1003L, false, false, 200).run());
      sims.add(new Sim(keys, "enforced_unsigned", 1004L, true, false, 150).run());
      Sim stray = new Sim(keys, "not_enforced_stray_signatures", 1005L, false, true, 250);
      stray.serverChecks = false;
      sims.add(stray.run());
      root.add("sims", sims);
      Files.writeString(out, GSON.toJson(root) + "\n");
      System.out.println("golden: wrote " + out + " (" + Files.size(out) + " bytes)");
   }

   // ------------------------------------------------------------------ helpers

   static String hex(byte[] b) {
      StringBuilder sb = new StringBuilder(b.length * 2);
      for (byte x : b) {
         sb.append(Character.forDigit((x >> 4) & 15, 16)).append(Character.forDigit(x & 15, 16));
      }
      return sb.toString();
   }

   static byte[] unhex(String s) {
      byte[] b = new byte[s.length() / 2];
      for (int i = 0; i < b.length; i++) {
         b[i] = (byte) Integer.parseInt(s.substring(2 * i, 2 * i + 2), 16);
      }
      return b;
   }

   /** Synthetic (non-RSA) signatures are written as "#<id>": 8 blocks of SHA-256(be32(id) || be32(block)). */
   static final Map<java.nio.ByteBuffer, Integer> SYNTH = new HashMap<>();

   static String hex(MessageSignature s) {
      if (s == null) {
         return null;
      }
      Integer id = SYNTH.get(java.nio.ByteBuffer.wrap(s.bytes()));
      return id != null ? "#" + id : hex(s.bytes());
   }

   static JsonElement hexOrNull(MessageSignature s) {
      return s == null ? JsonNull.INSTANCE : new JsonPrimitive(hex(s));
   }

   static JsonArray sigList(List<MessageSignature> l) {
      JsonArray a = new JsonArray();
      for (MessageSignature s : l) {
         a.add(hex(s));
      }
      return a;
   }

   static MessageSignature randomSig(Random r) {
      try {
         int id = SYNTH.size();
         byte[] b = new byte[256];
         for (int block = 0; block < 8; block++) {
            java.security.MessageDigest md = java.security.MessageDigest.getInstance("SHA-256");
            md.update(java.nio.ByteBuffer.allocate(8).putInt(id).putInt(block).array());
            System.arraycopy(md.digest(), 0, b, block * 32, 32);
         }
         SYNTH.put(java.nio.ByteBuffer.wrap(b), id);
         return new MessageSignature(b);
      } catch (Exception e) {
         throw new IllegalStateException(e);
      }
   }

   static String digest(List<MessageSignature> l) throws Exception {
      java.security.MessageDigest md = java.security.MessageDigest.getInstance("SHA-256");
      for (MessageSignature s : l) {
         md.update(s == null ? new byte[1] : s.bytes());
      }
      return hex(md.digest());
   }

   @SuppressWarnings({"rawtypes", "unchecked"})
   static byte[] encode(Object streamCodec, Object packet) {
      FriendlyByteBuf buf = new FriendlyByteBuf(Unpooled.buffer());
      ((StreamCodec) streamCodec).encode(buf, packet);
      byte[] b = new byte[buf.readableBytes()];
      buf.readBytes(b);
      return b;
   }

   /** 26.1.2/26.2 take a nullable MessageSignature, 26.3 an Optional. */
   static ServerboundChatPacket chatPacket(String content, Instant ts, long salt, MessageSignature sig, LastSeenMessages.Update update) throws Exception {
      Constructor<?> c = ServerboundChatPacket.class.getDeclaredConstructors()[0];
      for (Constructor<?> x : ServerboundChatPacket.class.getDeclaredConstructors()) {
         if (x.getParameterCount() == 5) {
            c = x;
         }
      }
      Object sigArg = c.getParameterTypes()[3] == Optional.class ? Optional.ofNullable(sig) : sig;
      return (ServerboundChatPacket) c.newInstance(content, ts, salt, sigArg, update);
   }

   static JsonObject updateJson(LastSeenMessages.Update u) {
      JsonObject o = new JsonObject();
      o.addProperty("offset", u.offset());
      byte[] bits = new byte[3];
      byte[] src = u.acknowledged().toByteArray();
      System.arraycopy(src, 0, bits, 0, Math.min(3, src.length));
      o.addProperty("acknowledged", hex(bits));
      o.addProperty("checksum", (int) u.checksum());
      return o;
   }

   // ------------------------------------------------------------------ keys

   static class PlayerKey {
      UUID id;
      PrivateKey priv;
      PublicKey pub;
      Instant expiresAt;
      Instant refreshedAfter;
      byte[] keySignature;

      ProfilePublicKey.Data data() {
         return new ProfilePublicKey.Data(expiresAt, pub, keySignature);
      }

      JsonObject json() {
         JsonObject o = new JsonObject();
         o.addProperty("profile_id", id.toString());
         o.addProperty("private_pem", Crypt.pemRsaPrivateKeyToString(priv));
         o.addProperty("public_pem", Crypt.rsaPublicKeyToString(pub));
         o.addProperty("public_der", hex(pub.getEncoded()));
         o.addProperty("expires_at", expiresAt.toString());
         o.addProperty("expires_at_millis", expiresAt.toEpochMilli());
         o.addProperty("refreshed_after", refreshedAfter.toString());
         o.addProperty("key_signature", hex(keySignature));
         return o;
      }
   }

   static class Keys {
      PrivateKey servicesPriv;
      PublicKey servicesPub;
      PlayerKey self = new PlayerKey();
      List<PlayerKey> others = new ArrayList<>();

      static byte[] signedPayload(UUID id, Instant expiresAt, PublicKey key) {
         byte[] kb = key.getEncoded();
         java.nio.ByteBuffer bb = java.nio.ByteBuffer.allocate(24 + kb.length);
         bb.putLong(id.getMostSignificantBits()).putLong(id.getLeastSignificantBits()).putLong(expiresAt.toEpochMilli()).put(kb);
         return bb.array();
      }

      static Keys loadOrCreate(Path file) throws Exception {
         KeyFactory kf = KeyFactory.getInstance("RSA");
         JsonObject o;
         if (Files.exists(file)) {
            o = JsonParser.parseString(Files.readString(file)).getAsJsonObject();
         } else {
            KeyPairGenerator gen = KeyPairGenerator.getInstance("RSA");
            o = new JsonObject();
            gen.initialize(4096);
            KeyPair services = gen.generateKeyPair();
            o.addProperty("services_private", Base64.getEncoder().encodeToString(services.getPrivate().getEncoded()));
            o.addProperty("services_public", Base64.getEncoder().encodeToString(services.getPublic().getEncoded()));
            gen.initialize(2048);
            JsonArray players = new JsonArray();
            // Mojang-style timestamps: microsecond precision, which must be floored to millis on the wire.
            String[] expiries = {
               "2099-03-04T05:06:07.891234Z", "2098-01-01T00:00:00Z", "2097-12-31T23:59:59.999999999Z", "2001-02-03T04:05:06.007Z", "2096-06-06T06:06:06.5Z"
            };
            for (int i = 0; i < expiries.length; i++) {
               KeyPair kp = gen.generateKeyPair();
               JsonObject p = new JsonObject();
               p.addProperty("id", new UUID(0x1111222233334444L + i * 0x0101010101010101L, 0x8555666677778888L ^ (i * 0x9E3779B97F4A7C15L)).toString());
               p.addProperty("private", Base64.getEncoder().encodeToString(kp.getPrivate().getEncoded()));
               p.addProperty("public", Base64.getEncoder().encodeToString(kp.getPublic().getEncoded()));
               p.addProperty("expires_at", expiries[i]);
               players.add(p);
            }
            o.add("players", players);
            Files.writeString(file, GSON.toJson(o) + "\n");
         }
         Keys k = new Keys();
         k.servicesPriv = kf.generatePrivate(new PKCS8EncodedKeySpec(Base64.getDecoder().decode(o.get("services_private").getAsString())));
         k.servicesPub = kf.generatePublic(new X509EncodedKeySpec(Base64.getDecoder().decode(o.get("services_public").getAsString())));
         int i = 0;
         for (JsonElement e : o.getAsJsonArray("players")) {
            JsonObject p = e.getAsJsonObject();
            PlayerKey pk = i == 0 ? k.self : new PlayerKey();
            pk.id = UUID.fromString(p.get("id").getAsString());
            pk.priv = kf.generatePrivate(new PKCS8EncodedKeySpec(Base64.getDecoder().decode(p.get("private").getAsString())));
            pk.pub = kf.generatePublic(new X509EncodedKeySpec(Base64.getDecoder().decode(p.get("public").getAsString())));
            pk.expiresAt = Instant.parse(p.get("expires_at").getAsString());
            pk.refreshedAfter = pk.expiresAt.minus(Duration.ofHours(8));
            Signature s = Signature.getInstance("SHA1withRSA");
            s.initSign(k.servicesPriv);
            s.update(signedPayload(pk.id, pk.expiresAt, pk.pub));
            pk.keySignature = s.sign();
            if (i != 0) {
               k.others.add(pk);
            }
            i++;
         }
         return k;
      }
   }

   static JsonObject keysSection(Keys keys) throws Exception {
      JsonObject o = new JsonObject();
      o.addProperty("services_public_der", hex(keys.servicesPub.getEncoded()));
      // Shape of GET api.minecraftservices.com/publickeys
      JsonObject pk = new JsonObject();
      JsonArray arr = new JsonArray();
      JsonObject kd = new JsonObject();
      kd.addProperty("publicKey", Base64.getEncoder().encodeToString(keys.servicesPub.getEncoded()));
      arr.add(kd);
      pk.add("profilePropertyKeys", arr);
      pk.add("playerCertificateKeys", arr);
      o.addProperty("publickeys_response", GSON.toJson(pk));
      o.add("self", keys.self.json());
      // Shape of POST api.minecraftservices.com/player/certificates
      JsonObject cert = new JsonObject();
      JsonObject kp = new JsonObject();
      kp.addProperty("privateKey", Crypt.pemRsaPrivateKeyToString(keys.self.priv));
      kp.addProperty("publicKey", Crypt.rsaPublicKeyToString(keys.self.pub));
      cert.add("keyPair", kp);
      cert.addProperty("publicKeySignature", Base64.getEncoder().encodeToString(new byte[512]));
      cert.addProperty("publicKeySignatureV2", Base64.getEncoder().encodeToString(keys.self.keySignature));
      cert.addProperty("expiresAt", keys.self.expiresAt.toString());
      cert.addProperty("refreshedAfter", keys.self.refreshedAfter.toString());
      o.addProperty("certificates_response", GSON.toJson(cert));

      // Round trip through the real parsers.
      PrivateKey parsedPriv = Crypt.stringToPemRsaPrivateKey(kp.get("privateKey").getAsString());
      PublicKey parsedPub = Crypt.stringToRsaPublicKey(kp.get("publicKey").getAsString());
      if (!parsedPriv.equals(keys.self.priv) || !parsedPub.equals(keys.self.pub)) {
         throw new IllegalStateException("pem round trip");
      }
      SignatureValidator services = SignatureValidator.from(keys.servicesPub, "SHA1withRSA");
      JsonArray others = new JsonArray();
      for (PlayerKey p : keys.others) {
         ProfilePublicKey.createValidated(services, p.id, p.data());
         others.add(p.json());
      }
      o.add("others", others);
      ProfilePublicKey.createValidated(services, keys.self.id, keys.self.data());
      // validation failures: wrong profile id, tampered expiry
      JsonArray bad = new JsonArray();
      for (int i = 0; i < 2; i++) {
         PlayerKey p = keys.others.get(0);
         UUID id = i == 0 ? keys.self.id : p.id;
         ProfilePublicKey.Data d = i == 0 ? p.data() : new ProfilePublicKey.Data(p.expiresAt.plusMillis(1), p.pub, p.keySignature);
         boolean ok;
         try {
            ProfilePublicKey.createValidated(services, id, d);
            ok = true;
         } catch (ProfilePublicKey.ValidationException e) {
            ok = false;
         }
         JsonObject b = new JsonObject();
         b.addProperty("profile_id", id.toString());
         b.addProperty("expires_at_millis", d.expiresAt().toEpochMilli());
         b.addProperty("public_der", hex(d.key().getEncoded()));
         b.addProperty("key_signature", hex(d.keySignature()));
         b.addProperty("valid", ok);
         bad.add(b);
      }
      o.add("validation_cases", bad);

      UUID sessionId = UUID.fromString("0a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d");
      RemoteChatSession.Data data = new RemoteChatSession.Data(sessionId, keys.self.data());
      o.addProperty("session_id", sessionId.toString());
      o.addProperty("session_update_packet", hex(encode(ServerboundChatSessionUpdatePacket.STREAM_CODEC, new ServerboundChatSessionUpdatePacket(data))));
      return o;
   }

   // ------------------------------------------------------------------ authlib (join body + error mapping)

   static Class<?> authlibClass(String simpleName, String... packages) throws Exception {
      for (String p : packages) {
         try {
            return Class.forName("com.mojang.authlib." + p + "." + simpleName);
         } catch (ClassNotFoundException e) {
            // try the next package (authlib 10 moved yggdrasil.* to services.*)
         }
      }
      throw new ClassNotFoundException(simpleName);
   }

   static final char BS = (char) 92;

   static JsonObject authlibSection() throws Exception {
      JsonObject o = new JsonObject();
      com.mojang.authlib.minecraft.client.ObjectMapper mapper = com.mojang.authlib.minecraft.client.ObjectMapper.create();
      Class<?> joinClass = authlibClass("JoinMinecraftServerRequest", "yggdrasil.request", "services.request");
      Constructor<?> joinCtor = joinClass.getDeclaredConstructors()[0];
      joinCtor.setAccessible(true);
      String[][] joins = {
         {"eyJhbGciOiJIUzI1NiJ9.eyJ4dWlkIjoiMSJ9.c2ln-_", "069a79f4-44e9-4726-a5be-fca90e38aaf5", "-7c9d5b0044c130109a5d7b5fb5c317c02b4e28c1"},
         {"plain", "00000000-0000-0000-0000-000000000001", "4ed1f46bbe04bc756bcb17c0c7ce3e4632f06a48"},
         {"we<ird>&'=" + (char) 34 + BS + "/ t" + (char) 9 + "ok" + (char) 1 + "é" + (char) 0x2028 + (char) 127, "ffffffff-ffff-ffff-ffff-ffffffffffff", "0"},
      };
      JsonArray ja = new JsonArray();
      for (String[] j : joins) {
         Object request = joinCtor.newInstance(j[0], UUID.fromString(j[1]), j[2]);
         JsonObject c = new JsonObject();
         c.addProperty("access_token", j[0]);
         c.addProperty("profile_id", j[1]);
         c.addProperty("server_id", j[2]);
         c.addProperty("body_hex", hex(mapper.writeValueAsString(request).getBytes(StandardCharsets.UTF_8)));
         ja.add(c);
      }
      o.add("join_bodies", ja);

      Class<?> errorClass = authlibClass("ErrorResponse", "yggdrasil.response", "services.response");
      Constructor<?> httpCtor = com.mojang.authlib.exceptions.MinecraftClientHttpException.class.getConstructor(int.class, errorClass);
      Object[][] errors = {
         {403, "{'error':'ForbiddenOperationException','errorMessage':'Invalid token.'}"}, {403, "{'error':'forbiddenoperationexception'}"},
         {403, "{'error':'InsufficientPrivilegesException','errorMessage':'Multiplayer is disabled'}"}, {403, "{'error':'multiplayer.access.banned'}"},
         {403, "{'error':'FORCED_USERNAME_CHANGE','errorMessage':'rename'}"}, {401, "{'error':'Unauthorized'}"}, {401, null}, {401, "{}"}, {500, "{'error':'Internal Server Error'}"},
         {503, null}, {429, "{'path':'/session/minecraft/join','error':'TooManyRequestsException','errorMessage':'Too many requests'}"}, {403, "{'error':'SomethingElse'}"},
         {404, null}, {400, "{}"}, {400, "{'error':'','errorMessage':''}"}, {502, "{'errorMessage':'Bad gateway'}"}, {403, "{'errorMessage':'only a message'}"},
         {500, "{'error':'ForbiddenOperationException'}"}, {401, "{'error':'InsufficientPrivilegesException'}"},
      };
      JsonArray ea = new JsonArray();
      for (Object[] e : errors) {
         String json = e[1] == null ? null : ((String) e[1]).replace((char) 39, (char) 34);
         Object response = json == null ? null : mapper.readValue(json, errorClass);
         com.mojang.authlib.exceptions.MinecraftClientException ex = (com.mojang.authlib.exceptions.MinecraftClientException) httpCtor.newInstance(e[0], response);
         com.mojang.authlib.exceptions.AuthenticationException auth = ex.toAuthenticationException();
         JsonObject c = new JsonObject();
         c.addProperty("status", (Integer) e[0]);
         c.add("body", json == null ? JsonNull.INSTANCE : new JsonPrimitive(json));
         c.addProperty("client_message", ex.getMessage());
         c.addProperty("exception", auth.getClass().getSimpleName());
         c.add("message", auth.getMessage() == null ? JsonNull.INSTANCE : new JsonPrimitive(auth.getMessage()));
         ea.add(c);
      }
      o.add("http_errors", ea);
      return o;
   }

   // ------------------------------------------------------------------ chain

   static JsonObject chainSection(Keys keys) throws Exception {
      JsonObject o = new JsonObject();
      UUID sessionId = UUID.fromString("f0e1d2c3-b4a5-4697-8879-6a5b4c3d2e1f");
      o.addProperty("profile_id", keys.self.id.toString());
      o.addProperty("session_id", sessionId.toString());
      SignedMessageChain chain = new SignedMessageChain(keys.self.id, sessionId);
      SignedMessageChain.Encoder encoder = chain.encoder(Signer.from(keys.self.priv, "SHA256withRSA"));
      Random r = new Random(42);
      String[] contents = {
         "hello", "", "a", "héllo wörld", "日本語のテキスト", "emoji 😀 pair", "x".repeat(256), "é".repeat(256), "tab\there", " leading and trailing ",
         "😀".repeat(128)
      };
      long[] times = {0L, 1L, 999L, 1000L, 1789000000123L, 1789000000999L, -1L, -1000L, -1001L, 253402300799999L, 1789000001000L, 1789000001001L};
      List<MessageSignature> pool = new ArrayList<>();
      JsonArray steps = new JsonArray();
      for (int i = 0; i < 40; i++) {
         String content = contents[i % contents.length];
         Instant ts = Instant.ofEpochMilli(times[i % times.length]);
         long salt = i == 0 ? 0L : i == 1 ? Long.MIN_VALUE : i == 2 ? -1L : r.nextLong();
         List<MessageSignature> seen = new ArrayList<>();
         int n = i < 3 ? 0 : r.nextInt(21);
         for (int j = 0; j < n; j++) {
            seen.add(pool.isEmpty() || r.nextInt(3) == 0 ? randomSig(r) : pool.get(r.nextInt(pool.size())));
         }
         SignedMessageBody body = new SignedMessageBody(content, ts, salt, new LastSeenMessages(seen));
         SignedMessageLink link = new SignedMessageLink(i, keys.self.id, sessionId);
         java.io.ByteArrayOutputStream payload = new java.io.ByteArrayOutputStream();
         PlayerChatMessage.updateSignature(b -> payload.write(b, 0, b.length), link, body);
         MessageSignature sig = encoder.pack(body);
         pool.add(sig);
         PlayerChatMessage msg = new PlayerChatMessage(link, sig, body, null, FilterMask.PASS_THROUGH);
         if (!msg.verify(SignatureValidator.from(keys.self.pub, "SHA256withRSA"))) {
            throw new IllegalStateException("self verify");
         }
         JsonObject s = new JsonObject();
         s.addProperty("index", i);
         s.addProperty("content", content);
         s.addProperty("content_utf16", hex(content.getBytes(StandardCharsets.UTF_16BE)));
         s.addProperty("timestamp_millis", ts.toEpochMilli());
         s.addProperty("salt", salt);
         s.add("last_seen", sigList(seen));
         s.addProperty("last_seen_checksum", (int) new LastSeenMessages(seen).computeChecksum());
         s.addProperty("payload", hex(payload.toByteArray()));
         s.addProperty("signature", hex(sig));
         steps.add(s);
      }
      o.add("steps", steps);
      return o;
   }

   // ------------------------------------------------------------------ tracker

   static JsonObject trackerSection() throws Exception {
      JsonObject o = new JsonObject();
      JsonArray scripts = new JsonArray();
      for (long seed = 1; seed <= 6; seed++) {
         Random r = new Random(seed);
         LastSeenMessagesTracker t = new LastSeenMessagesTracker(20);
         List<MessageSignature> pool = new ArrayList<>();
         // a signature whose checksum byte would be 0 is rare; force some structured ones too
         JsonArray ops = new JsonArray();
         int count = seed == 1 ? 60 : 400;
         for (int i = 0; i < count; i++) {
            JsonObject op = new JsonObject();
            int k = r.nextInt(100);
            if (k < 55 || pool.isEmpty()) {
               MessageSignature sig = !pool.isEmpty() && r.nextInt(6) == 0 ? pool.get(pool.size() - 1 - r.nextInt(Math.min(3, pool.size()))) : randomSig(r);
               boolean shown = r.nextInt(5) != 0;
               pool.add(sig);
               op.addProperty("op", "add");
               op.addProperty("sig", hex(sig));
               op.addProperty("shown", shown);
               op.addProperty("result", t.addPending(sig, shown));
            } else if (k < 70) {
               MessageSignature sig = r.nextInt(8) == 0 ? randomSig(r) : pool.get(pool.size() - 1 - r.nextInt(Math.min(25, pool.size())));
               op.addProperty("op", "ignore");
               op.addProperty("sig", hex(sig));
               t.ignorePending(sig);
            } else if (k < 92) {
               LastSeenMessagesTracker.Update u = t.generateAndApplyUpdate();
               op.addProperty("op", "update");
               op.add("update", updateJson(u.update()));
               op.addProperty("last_seen_count", u.lastSeen().entries().size());
               op.addProperty("last_seen_digest", digest(u.lastSeen().entries()));
            } else {
               op.addProperty("op", "clear_offset");
               op.addProperty("result", t.getAndClearOffset());
            }
            op.addProperty("offset_after", t.offset());
            ops.add(op);
         }
         scripts.add(ops);
      }
      o.add("scripts", scripts);
      // checksum corner cases, including the "0 becomes 1" rule
      JsonArray checks = new JsonArray();
      Random r = new Random(7);
      int zeros = 0;
      for (int i = 0; i < 4000 && checks.size() < 40; i++) {
         List<MessageSignature> l = new ArrayList<>();
         int n = i % 21;
         for (int j = 0; j < n; j++) {
            l.add(randomSig(r));
         }
         LastSeenMessages lsm = new LastSeenMessages(l);
         int raw = 1;
         for (MessageSignature s : l) {
            raw = 31 * raw + s.checksum();
         }
         boolean zero = (byte) raw == 0;
         if (i < 25 || (zero && zeros++ < 15)) {
            JsonObject c = new JsonObject();
            c.add("entries", sigList(l));
            c.addProperty("checksum", (int) lsm.computeChecksum());
            c.addProperty("raw_zero", zero);
            checks.add(c);
         }
      }
      o.add("checksums", checks);
      return o;
   }

   // ------------------------------------------------------------------ cache

   static JsonObject cacheSection() throws Exception {
      JsonObject o = new JsonObject();
      Field f = MessageSignatureCache.class.getDeclaredField("entries");
      f.setAccessible(true);
      JsonArray scripts = new JsonArray();
      for (long seed = 11; seed <= 14; seed++) {
         Random r = new Random(seed);
         int capacity = seed == 11 ? 8 : 128;
         MessageSignatureCache cache = new MessageSignatureCache(capacity);
         List<MessageSignature> pool = new ArrayList<>();
         JsonArray ops = new JsonArray();
         for (int i = 0; i < (seed == 11 ? 60 : 250); i++) {
            JsonObject op = new JsonObject();
            int k = r.nextInt(10);
            if (k < 6 || pool.isEmpty()) {
               List<MessageSignature> seen = new ArrayList<>();
               int n = r.nextInt(21);
               for (int j = 0; j < n; j++) {
                  seen.add(pool.isEmpty() || r.nextInt(4) == 0 ? randomSig(r) : pool.get(pool.size() - 1 - r.nextInt(Math.min(40, pool.size()))));
               }
               MessageSignature sig = r.nextInt(5) == 0 ? null : (!pool.isEmpty() && r.nextInt(8) == 0 ? pool.get(r.nextInt(pool.size())) : randomSig(r));
               pool.addAll(seen);
               if (sig != null) {
                  pool.add(sig);
               }
               SignedMessageBody body = new SignedMessageBody("x", Instant.EPOCH, 0L, new LastSeenMessages(seen));
               cache.push(body, sig);
               op.addProperty("op", "push");
               op.add("last_seen", sigList(seen));
               op.add("sig", hexOrNull(sig));
            } else {
               MessageSignature sig = r.nextInt(5) == 0 ? randomSig(r) : pool.get(r.nextInt(pool.size()));
               op.addProperty("op", "pack");
               op.addProperty("sig", hex(sig));
               op.addProperty("result", cache.pack(sig));
            }
            MessageSignature[] entries = (MessageSignature[]) f.get(cache);
            // digest over all slots (a null slot hashes as one 0 byte)
            op.addProperty("entries_digest", digest(java.util.Arrays.asList(entries)));
            ops.add(op);
         }
         JsonObject s = new JsonObject();
         s.addProperty("capacity", capacity);
         s.add("ops", ops);
         scripts.add(s);
      }
      o.add("scripts", scripts);
      return o;
   }

   // ------------------------------------------------------------------ commands

   static final class SelectorSource implements PermissionSetSupplier {
      @Override
      public PermissionSet permissions() {
         return PermissionSet.ALL_PERMISSIONS;
      }
   }

   /** A source that may use nodes flagged "restricted" (the client's normal suggestionsProvider). */
   static class Src {
      final boolean restrictedAllowed;

      Src(boolean restrictedAllowed) {
         this.restrictedAllowed = restrictedAllowed;
      }
   }

   static final class SrcSel extends Src implements PermissionSetSupplier {
      SrcSel() {
         super(true);
      }

      @Override
      public PermissionSet permissions() {
         return PermissionSet.ALL_PERMISSIONS;
      }
   }

   static LiteralArgumentBuilder<Src> lit(String s) {
      return LiteralArgumentBuilder.literal(s);
   }

   static <T> RequiredArgumentBuilder<Src, T> arg(String s, ArgumentType<T> t) {
      return RequiredArgumentBuilder.argument(s, t);
   }

   static CommandDispatcher<Src> buildDispatcher() {
      CommandDispatcher<Src> d = new CommandDispatcher<>();
      com.mojang.brigadier.Command<Src> x = c -> 0;
      LiteralCommandNode<Src> msg = d.register(
         lit("msg").then(arg("targets", StringArgumentType.word()).then(arg("message", MessageArgument.message()).executes(x)))
      );
      d.register(lit("tell").redirect(msg));
      d.register(lit("w").redirect(msg));
      d.register(lit("say").then(arg("message", MessageArgument.message()).executes(x)));
      d.register(lit("me").then(arg("action", MessageArgument.message()).executes(x)));
      d.register(lit("teammsg").then(arg("message", MessageArgument.message()).executes(x)));
      d.register(lit("tm").redirect(d.getRoot().getChild("teammsg")));
      d.register(
         lit("ban")
            .requires(s -> s.restrictedAllowed)
            .then(arg("targets", StringArgumentType.word()).executes(x).then(arg("reason", MessageArgument.message()).executes(x)))
      );
      d.register(lit("kick").then(arg("targets", StringArgumentType.string()).executes(x).then(arg("reason", MessageArgument.message()).executes(x))));
      // execute ... run <root redirect>: signable arguments behind a root redirect are NOT collected.
      LiteralCommandNode<Src> execute = d.register(lit("execute"));
      d.register(
         lit("execute")
            .then(lit("run").redirect(d.getRoot()))
            .then(lit("as").then(arg("targets", StringArgumentType.word()).redirect(execute)))
            .then(lit("if").then(lit("score").then(arg("value", IntegerArgumentType.integer(0, 100)).redirect(execute))))
      );
      // ambiguity: two argument children (insertion order matters), numbers, bools, greedy strings
      d.register(
         lit("amb")
            .then(arg("n", IntegerArgumentType.integer()).then(arg("message", MessageArgument.message()).executes(x)))
            .then(arg("word", StringArgumentType.word()).then(arg("other", MessageArgument.message()).executes(x)))
      );
      d.register(
         lit("num")
            .then(arg("f", FloatArgumentType.floatArg(-10.0F, 10.0F)).then(arg("d", DoubleArgumentType.doubleArg()).then(arg("l", LongArgumentType.longArg(5L))
               .then(arg("b", BoolArgumentType.bool()).then(arg("message", MessageArgument.message()).executes(x))))))
      );
      d.register(lit("greedy").then(arg("text", StringArgumentType.greedyString()).executes(x)));
      d.register(lit("two").then(arg("message", MessageArgument.message()).executes(x)).then(lit("fixed").then(arg("message", MessageArgument.message()).executes(x))));
      // same argument name twice along one path: the later value overwrites (Map keyed by name)
      d.register(lit("dup").then(arg("message", StringArgumentType.word()).then(arg("message", MessageArgument.message()).executes(x))));
      d.register(lit("noexec").then(arg("message", MessageArgument.message())));
      d.register(lit("hidden").requires(s -> s.restrictedAllowed).then(arg("message", MessageArgument.message()).executes(x)));
      return d;
   }

   static JsonObject describeArgType(ArgumentType<?> t) {
      JsonObject o = new JsonObject();
      if (t instanceof MessageArgument) {
         o.addProperty("parser", "minecraft:message");
      } else if (t instanceof StringArgumentType s) {
         o.addProperty("parser", "brigadier:string");
         o.addProperty("kind", s.getType().name());
      } else if (t instanceof IntegerArgumentType i) {
         o.addProperty("parser", "brigadier:integer");
         o.addProperty("min", i.getMinimum());
         o.addProperty("max", i.getMaximum());
      } else if (t instanceof LongArgumentType i) {
         o.addProperty("parser", "brigadier:long");
         o.addProperty("min", i.getMinimum());
         o.addProperty("max", i.getMaximum());
      } else if (t instanceof FloatArgumentType i) {
         o.addProperty("parser", "brigadier:float");
         o.addProperty("min", i.getMinimum());
         o.addProperty("max", i.getMaximum());
      } else if (t instanceof DoubleArgumentType i) {
         o.addProperty("parser", "brigadier:double");
         o.addProperty("min", i.getMinimum());
         o.addProperty("max", i.getMaximum());
      } else if (t instanceof BoolArgumentType) {
         o.addProperty("parser", "brigadier:bool");
      } else {
         throw new IllegalArgumentException(t.toString());
      }
      return o;
   }

   /** Dumps the tree in the same shape as ClientboundCommandsPacket (node list, child indices, redirect index, flags). */
   static JsonObject describeTree(CommandDispatcher<Src> d) {
      Map<CommandNode<Src>, Integer> ids = new IdentityHashMap<>();
      List<CommandNode<Src>> order = new ArrayList<>();
      java.util.ArrayDeque<CommandNode<Src>> queue = new java.util.ArrayDeque<>();
      queue.add(d.getRoot());
      ids.put(d.getRoot(), 0);
      order.add(d.getRoot());
      while (!queue.isEmpty()) {
         CommandNode<Src> n = queue.poll();
         List<CommandNode<Src>> next = new ArrayList<>(n.getChildren());
         if (n.getRedirect() != null) {
            next.add(n.getRedirect());
         }
         for (CommandNode<Src> c : next) {
            if (!ids.containsKey(c)) {
               ids.put(c, order.size());
               order.add(c);
               queue.add(c);
            }
         }
      }
      JsonArray nodes = new JsonArray();
      for (CommandNode<Src> n : order) {
         JsonObject o = new JsonObject();
         if (n instanceof LiteralCommandNode<Src> l) {
            o.addProperty("type", "literal");
            o.addProperty("name", l.getLiteral());
         } else if (n instanceof ArgumentCommandNode<Src, ?> a) {
            o.addProperty("type", "argument");
            o.addProperty("name", a.getName());
            o.add("arg", describeArgType(a.getType()));
         } else {
            o.addProperty("type", "root");
         }
         o.addProperty("executable", n.getCommand() != null);
         o.addProperty("restricted", !n.canUse(new Src(false)));
         JsonArray ch = new JsonArray();
         for (CommandNode<Src> c : n.getChildren()) {
            ch.add(ids.get(c));
         }
         o.add("children", ch);
         if (n.getRedirect() != null) {
            o.addProperty("redirect", ids.get(n.getRedirect()));
         }
         nodes.add(o);
      }
      JsonObject t = new JsonObject();
      t.add("nodes", nodes);
      t.addProperty("root", 0);
      return t;
   }

   static final String[] COMMANDS = {
      "say hello world", "say", "say ", "say  double space", "me waves", "msg Steve hi there", "msg Steve", "msg Steve ", "msg  Steve hi", "tell Alex secret stuff",
      "w Alex x", "teammsg go go go", "tm go", "ban griefer", "ban griefer for being rude", "kick \"quoted name\" bye now", "kick 'q' ", "kick \"unterminated bye",
      "execute run say hidden behind root redirect", "execute as Steve run say also hidden", "execute as Steve as Alex run me nope", "execute if score 50 run say x",
      "execute if score 500 run say x", "execute run", "execute", "amb 12 a message", "amb twelve another message", "amb 12x mixed", "amb -5 neg", "amb 99999999999 big",
      "num 1.5 2.25 7 true the message", "num 1.5 2.25 7 false", "num 11 2 7 true m", "num 1.5 2 3 true too low", "num .5 -.5 5 true ok", "num 1. 2 5 true dot",
      "num 1.5 2.25 7 maybe m", "num - 2 5 true bad", "num 1.5 1e5 7 true exp", "greedy any text at all", "two fixed literal wins", "two fixedx arg wins", "two fixed",
      "dup first second third", "noexec not executable but parsed", "hidden restricted message", "unknown command here", "", " say leading space", "SAY upper",
      "say trailing ", "say unicode 😀 héllo", "say " + "x".repeat(256), "say " + "x".repeat(257), "say " + "😀".repeat(128), "say " + "😀".repeat(129),
      "say @a hello", "say hi @e and @p", "say mail me@example.com", "say trailing @", "say @x unknown type", "say @", "say @@a", "say a@sb", "msg Steve @r @s @n",
      "say @a[", "say @e[type=", "say @e[limit=1] ok", "say @e[limit=0] bad", "say @p[] empty", "say @a[foo=bar]", "say @e[name=\"x y\"] z", "msg Steve " + "y".repeat(256),
      "msg Steve " + "y".repeat(257), "say tab\tseparated", "msg Steve\thi", "say é".repeat(1)
   };

   static JsonObject commandsSection(Keys keys) throws Exception {
      JsonObject o = new JsonObject();
      CommandDispatcher<Src> d = buildDispatcher();
      o.add("tree", describeTree(d));
      JsonArray cases = new JsonArray();
      Src[] sources = {new Src(true), new Src(false), new SrcSel()};
      String[] names = {"normal", "restricted_denied", "selectors"};
      for (String cmd : COMMANDS) {
         JsonObject c = new JsonObject();
         c.addProperty("command", cmd);
         for (int i = 0; i < sources.length; i++) {
            ParseResults<Src> parse = d.parse(cmd, sources[i]);
            SignableCommand<Src> sc = SignableCommand.of(parse);
            JsonArray a = new JsonArray();
            for (SignableCommand.Argument<Src> arg : sc.arguments()) {
               JsonObject ao = new JsonObject();
               ao.addProperty("name", arg.name());
               ao.addProperty("value", arg.value());
               a.add(ao);
            }
            JsonObject r = new JsonObject();
            r.add("signable", a);
            // ClientPacketListener.isValidCommand
            boolean valid = !parse.getReader().canRead() && parse.getExceptions().isEmpty() && parse.getContext().getLastChild().getCommand() != null;
            r.addProperty("valid", valid);
            r.addProperty("cursor", parse.getReader().getCursor());
            r.addProperty("errors", parse.getExceptions().size());
            c.add(names[i], r);
         }
         cases.add(c);
      }
      o.add("cases", cases);
      return o;
   }

   // ------------------------------------------------------------------ session simulation

   /** GLUE: ChatTrustLevel + the parts of ChatListener.showMessageToPlayer that decide "wasShown". */
   static boolean showMessageToPlayer(PlayerChatMessage message, Instant received, boolean onlyShowSecure, boolean blocked, boolean friendOnly, boolean canReceive) {
      boolean notSecure = !message.hasSignature() || message.hasExpiredClient(received);
      if (onlyShowSecure && notSecure) {
         return false;
      }
      if (!blocked && !message.isFullyFiltered()) {
         if (hasFriendOnly && friendOnly) {
            return false;
         }
         return canReceive;
      }
      return false;
   }

   static class Remote {
      PlayerKey key;
      UUID sessionId;
      SignedMessageChain.Encoder encoder;
      int index;
      boolean listed;
      boolean hasSession;
   }

   static class Sim {
      final Keys keys;
      final String name;
      final Random r;
      final boolean enforces;
      final boolean signed;
      final int steps;
      /** false: the scripted server misbehaves (signed messages from session-less senders), so the real server-side validators would desync. */
      boolean serverChecks = true;
      final JsonArray events = new JsonArray();
      final CommandDispatcher<Src> dispatcher = buildDispatcher();

      // --- client state (real classes)
      LastSeenMessagesTracker tracker = new LastSeenMessagesTracker(20);
      MessageSignatureCache clientCache = MessageSignatureCache.createDefault();
      SignedMessageChain.Encoder encoder = SignedMessageChain.Encoder.UNSIGNED;
      int clientNextChatIndex = 0;
      final Map<UUID, RemoteChatSession> clientSessions = new HashMap<>();
      final Map<UUID, SignedMessageValidator> clientValidators = new HashMap<>();
      final SignatureValidator services;

      // --- server state (real classes)
      MessageSignatureCache serverCache = MessageSignatureCache.createDefault();
      LastSeenMessagesValidator serverValidator = new LastSeenMessagesValidator(20);
      SignedMessageChain.Decoder serverDecoder;
      int serverNextChatIndex = 0;
      final List<Remote> remotes = new ArrayList<>();
      final List<MessageSignature> sent = new ArrayList<>();
      int selfIndex = 0;
      UUID selfSession;
      int keyGeneration = 0;
      long clock = 1789000000123L;
      PlayerChatMessage lastBroadcast;
      UUID lastBroadcastSender;

      Sim(Keys keys, String name, long seed, boolean enforces, boolean signed, int steps) {
         this.keys = keys;
         this.name = name;
         this.r = new Random(seed);
         this.enforces = enforces;
         this.signed = signed;
         this.steps = steps;
         this.services = SignatureValidator.from(keys.servicesPub, "SHA1withRSA");
         this.serverDecoder = SignedMessageChain.Decoder.unsigned(keys.self.id, () -> enforces);
      }

      SignedMessageValidator fallback() {
         return enforces ? SignedMessageValidator.REJECT_ALL : SignedMessageValidator.ACCEPT_UNSIGNED;
      }

      Instant now() {
         clock += r.nextInt(5) == 0 ? 0 : r.nextInt(4000);
         return Instant.ofEpochMilli(clock);
      }

      /** GLUE: ClientPacketListener.markMessageAsProcessed + sendChatAcknowledgement. */
      Integer markProcessed(MessageSignature signature, boolean wasShown) throws Exception {
         if (tracker.addPending(signature, wasShown) && tracker.offset() > 64) {
            int offset = tracker.getAndClearOffset();
            if (offset > 0) {
               if (serverChecks) {
                  serverValidator.applyOffset(offset);
               }
               return offset;
            }
         }
         return null;
      }

      /** ClientPacketListener.initializeChatSession for PlayerInfo `id`. */
      void playerInfo(UUID id, PlayerKey key, UUID sessionId, boolean corrupt) {
         JsonObject e = new JsonObject();
         e.addProperty("op", "player_info");
         e.addProperty("uuid", id.toString());
         if (key != null) {
            ProfilePublicKey.Data data = key.data();
            if (corrupt) {
               data = new ProfilePublicKey.Data(data.expiresAt().plusSeconds(1), data.key(), data.keySignature());
            }
            JsonObject s = new JsonObject();
            s.addProperty("session_id", sessionId.toString());
            s.addProperty("expires_at_millis", data.expiresAt().toEpochMilli());
            s.addProperty("public_der", hex(data.key().getEncoded()));
            s.addProperty("key_signature", hex(data.keySignature()));
            e.add("session", s);
            RemoteChatSession.Data sd = new RemoteChatSession.Data(sessionId, data);
            try {
               RemoteChatSession session = sd.validate(new com.mojang.authlib.GameProfile(id, "p"), services);
               clientSessions.put(id, session);
               clientValidators.put(id, session.createMessageValidator(ProfilePublicKey.EXPIRY_GRACE_PERIOD));
               e.addProperty("valid", true);
            } catch (ProfilePublicKey.ValidationException ex) {
               clientSessions.remove(id);
               clientValidators.put(id, fallback());
               e.addProperty("valid", false);
            }
         } else {
            e.add("session", JsonNull.INSTANCE);
            clientSessions.remove(id);
            clientValidators.put(id, fallback());
         }
         events.add(e);
      }

      /** Server -> client delivery of one player chat message (ServerGamePacketListenerImpl.sendPlayerChatMessage, real cache/validator). */
      void deliver(PlayerChatMessage message, boolean knownSender, Integer forceGlobalIndex, boolean corruptPacked) throws Exception {
         int globalIndex = serverNextChatIndex++;
         SignedMessageBody.Packed packed = message.signedBody().pack(serverCache);
         MessageSignature signature = message.signature();
         if (signature != null) {
            serverCache.push(message.signedBody(), signature);
            serverValidator.addPending(signature);
            sent.add(signature);
         }
         JsonObject e = new JsonObject();
         e.addProperty("op", "player_chat");
         int sentIndex = forceGlobalIndex != null ? forceGlobalIndex : globalIndex;
         e.addProperty("global_index", sentIndex);
         e.addProperty("sender", message.link().sender().toString());
         e.addProperty("index", message.link().index());
         e.add("signature", hexOrNull(signature));
         e.addProperty("content", message.signedContent());
         e.addProperty("timestamp_millis", message.timeStamp().toEpochMilli());
         e.addProperty("salt", message.salt());
         JsonArray ls = new JsonArray();
         List<MessageSignature.Packed> packedEntries = new ArrayList<>(packed.lastSeen().entries());
         if (corruptPacked) {
            packedEntries.add(new MessageSignature.Packed(127));
            packed = new SignedMessageBody.Packed(packed.content(), packed.timeStamp(), packed.salt(), new LastSeenMessages.Packed(packedEntries));
         }
         for (MessageSignature.Packed p : packedEntries) {
            if (p.fullSignature() != null) {
               ls.add(hex(p.fullSignature()));
            } else {
               ls.add(p.id());
            }
         }
         e.add("last_seen", ls);
         boolean hasUnsigned = message.unsignedContent() != null;
         e.add("unsigned_content", hasUnsigned ? new JsonPrimitive(message.unsignedContent().getString()) : JsonNull.INSTANCE);
         e.addProperty("filter", message.isFullyFiltered() ? "full" : message.filterMask().isEmpty() ? "pass" : "partial");
         Instant received = Instant.ofEpochMilli(clock + r.nextInt(50));
         boolean onlyShowSecure = r.nextInt(6) == 0;
         boolean blocked = r.nextInt(15) == 0;
         boolean friendOnly = r.nextInt(15) == 0;
         boolean canReceive = r.nextInt(15) != 0;
         e.addProperty("received_millis", received.toEpochMilli());
         e.addProperty("only_show_secure", onlyShowSecure);
         e.addProperty("blocked", blocked);
         e.addProperty("friend_only_restricted", friendOnly);
         e.addProperty("can_receive_player_messages", canReceive);
         e.addProperty("known_sender", knownSender);

         // ---- GLUE: ClientPacketListener.handlePlayerChat
         String outcome;
         Integer ack = null;
         int expected = clientNextChatIndex++;
         if (sentIndex != expected) {
            outcome = "disconnect:multiplayer.disconnect.bad_chat_index";
         } else {
            Optional<SignedMessageBody> body = packed.unpack(clientCache);
            if (body.isEmpty()) {
               outcome = "disconnect:multiplayer.disconnect.invalid_packet";
            } else {
               clientCache.push(body.get(), signature);
               UUID senderId = message.link().sender();
               if (!knownSender) {
                  // ChatListener.handleChatMessageError
                  if (signature != null) {
                     ack = markProcessed(signature, false);
                  }
                  outcome = "error";
               } else {
                  RemoteChatSession session = clientSessions.get(senderId);
                  SignedMessageLink link = session != null ? new SignedMessageLink(message.link().index(), senderId, session.sessionId()) : SignedMessageLink.unsigned(senderId);
                  PlayerChatMessage rebuilt = new PlayerChatMessage(link, signature, body.get(), message.unsignedContent(), message.filterMask());
                  PlayerChatMessage validated = clientValidators.get(senderId).updateAndValidate(rebuilt);
                  if (validated != null) {
                     // ChatListener.handlePlayerChatMessage
                     boolean wasShown = showMessageToPlayer(validated, received, onlyShowSecure, blocked, friendOnly, canReceive);
                     if (validated.signature() != null) {
                        ack = markProcessed(validated.signature(), wasShown);
                     }
                     outcome = wasShown ? "shown" : "hidden";
                  } else {
                     if (signature != null) {
                        ack = markProcessed(signature, false);
                     }
                     outcome = "error";
                  }
               }
            }
         }
         JsonObject x = new JsonObject();
         x.addProperty("outcome", outcome);
         x.add("ack", ack == null ? JsonNull.INSTANCE : new JsonPrimitive(ack));
         if (ack != null) {
            x.addProperty("ack_packet", hex(encode(ServerboundChatAckPacket.STREAM_CODEC, new ServerboundChatAckPacket(ack))));
         }
         x.addProperty("offset_after", tracker.offset());
         e.add("expect", x);
         events.add(e);
         lastBroadcast = message;
         lastBroadcastSender = message.link().sender();
      }

      void selfChat() throws Exception {
         String content = "self message " + r.nextInt(100000) + (r.nextInt(4) == 0 ? " 😀 ünï" : "");
         Instant timeStamp = now();
         long salt = r.nextLong();
         // ---- GLUE: ClientPacketListener.sendChat
         LastSeenMessagesTracker.Update lastSeenUpdate = tracker.generateAndApplyUpdate();
         MessageSignature signature = encoder.pack(new SignedMessageBody(content, timeStamp, salt, lastSeenUpdate.lastSeen()));
         ServerboundChatPacket packet = chatPacket(content, timeStamp, salt, signature, lastSeenUpdate.update());
         JsonObject e = new JsonObject();
         e.addProperty("op", "chat");
         e.addProperty("content", content);
         e.addProperty("now_millis", timeStamp.toEpochMilli());
         e.addProperty("salt", salt);
         JsonObject x = new JsonObject();
         x.add("signature", hexOrNull(signature));
         x.add("update", updateJson(lastSeenUpdate.update()));
         x.addProperty("packet", hex(encode(ServerboundChatPacket.STREAM_CODEC, packet)));
         e.add("expect", x);
         events.add(e);
         // ---- real server side: ServerGamePacketListenerImpl.handleChat
         PlayerChatMessage message;
         if (serverChecks) {
            LastSeenMessages lastSeen = serverValidator.applyUpdate(lastSeenUpdate.update());
            SignedMessageBody body = new SignedMessageBody(content, Instant.ofEpochMilli(timeStamp.toEpochMilli()), salt, lastSeen);
            try {
               message = serverDecoder.unpack(signature, body);
            } catch (SignedMessageChain.DecodeException ex) {
               if (enforces && !signed) {
                  return; // the server would kick / reject; nothing is broadcast
               }
               throw ex;
            }
            selfIndex++;
         } else {
            SignedMessageBody body = new SignedMessageBody(content, Instant.ofEpochMilli(timeStamp.toEpochMilli()), salt, lastSeenUpdate.lastSeen());
            message = new PlayerChatMessage(new SignedMessageLink(selfIndex++, keys.self.id, selfSession), signature, body, null, FilterMask.PASS_THROUGH);
         }
         int kind = r.nextInt(10);
         if (kind == 0) {
            message = message.withUnsignedContent(Component.literal("decorated " + content));
         } else if (kind == 1) {
            message = message.filter(FilterMask.FULLY_FILTERED);
         }
         deliver(message, true, null, false);
      }

      void selfCommand() throws Exception {
         String[] cmds = {
            "say hello " + r.nextInt(1000), "msg Steve psst " + r.nextInt(1000), "me dances", "ban griefer", "ban griefer reason " + r.nextInt(10),
            "execute run say behind redirect", "tm team text", "amb 5 five", "unknown thing", "kick 'a b' out you go", "say " + "z".repeat(257)
         };
         String command = cmds[r.nextInt(cmds.length)];
         // ---- GLUE: ClientPacketListener.sendCommand
         SignableCommand<Src> signableCommand = SignableCommand.of(dispatcher.parse(command, new Src(true)));
         JsonObject e = new JsonObject();
         e.addProperty("op", "command");
         e.addProperty("command", command);
         JsonObject x = new JsonObject();
         if (signableCommand.arguments().isEmpty()) {
            e.addProperty("now_millis", clock);
            e.addProperty("salt", 0L);
            x.addProperty("kind", "unsigned");
            x.addProperty("packet", hex(encode(ServerboundChatCommandPacket.STREAM_CODEC, new ServerboundChatCommandPacket(command))));
            e.add("expect", x);
            events.add(e);
            return;
         }
         Instant timeStamp = now();
         long salt = r.nextLong();
         LastSeenMessagesTracker.Update lastSeenUpdate = tracker.generateAndApplyUpdate();
         ArgumentSignatures argumentSignatures = ArgumentSignatures.signCommand(signableCommand, argument -> {
            SignedMessageBody signedBody = new SignedMessageBody(argument, timeStamp, salt, lastSeenUpdate.lastSeen());
            return encoder.pack(signedBody);
         });
         ServerboundChatCommandSignedPacket packet = new ServerboundChatCommandSignedPacket(command, timeStamp, salt, argumentSignatures, lastSeenUpdate.update());
         e.addProperty("now_millis", timeStamp.toEpochMilli());
         e.addProperty("salt", salt);
         x.addProperty("kind", "signed");
         JsonArray sigs = new JsonArray();
         for (ArgumentSignatures.Entry entry : argumentSignatures.entries()) {
            JsonObject s = new JsonObject();
            s.addProperty("name", entry.name());
            s.addProperty("signature", hex(entry.signature()));
            sigs.add(s);
         }
         x.add("argument_signatures", sigs);
         x.add("update", updateJson(lastSeenUpdate.update()));
         x.addProperty("packet", hex(encode(ServerboundChatCommandSignedPacket.STREAM_CODEC, packet)));
         e.add("expect", x);
         events.add(e);
         // ---- real server side: handleSignedChatCommand / collectSignedArguments
         if (!serverChecks) {
            selfIndex += argumentSignatures.entries().size();
            return;
         }
         LastSeenMessages lastSeen = serverValidator.applyUpdate(lastSeenUpdate.update());
         for (ArgumentSignatures.Entry entry : argumentSignatures.entries()) {
            SignableCommand.Argument<Src> expectedArg = signableCommand.getArgument(entry.name());
            SignedMessageBody body = new SignedMessageBody(expectedArg.value(), Instant.ofEpochMilli(timeStamp.toEpochMilli()), salt, lastSeen);
            PlayerChatMessage m = serverDecoder.unpack(entry.signature(), body);
            selfIndex++;
            // /say, /msg, /me broadcast the signed argument back as player chat
            if (r.nextBoolean()) {
               deliver(m, true, null, false);
            }
         }
      }

      void remoteChat() throws Exception {
         Remote p = remotes.get(r.nextInt(remotes.size()));
         String content = "remote " + r.nextInt(100000);
         int kind = r.nextInt(100);
         Instant ts = kind < 6 ? Instant.ofEpochMilli(clock - 421000 - r.nextInt(100000)) : now();
         long salt = r.nextLong();
         List<MessageSignature> seen = new ArrayList<>();
         int n = r.nextInt(8);
         for (int j = 0; j < n && !sent.isEmpty(); j++) {
            seen.add(r.nextInt(10) == 0 ? randomSig(r) : sent.get(sent.size() - 1 - r.nextInt(Math.min(60, sent.size()))));
         }
         PlayerChatMessage message;
         if (!p.hasSession) {
            // a player without a chat session: the server relays an unsigned message, or (rarely) one with a stray signature
            message = PlayerChatMessage.unsigned(p.key.id, content);
            if (kind >= 90 && (enforces || !serverChecks)) {
               message = new PlayerChatMessage(message.link(), randomSig(r), message.signedBody(), null, FilterMask.PASS_THROUGH);
            }
         } else {
            SignedMessageBody body = new SignedMessageBody(content, Instant.ofEpochMilli(ts.toEpochMilli()), salt, new LastSeenMessages(seen));
            int index = p.index++;
            MessageSignature sig = p.encoder.pack(body);
            if (kind >= 6 && kind < 9) {
               byte[] b = sig.bytes().clone();
               b[r.nextInt(256)] ^= 0x40;
               sig = new MessageSignature(b); // invalid signature: breaks this sender's chain on the client for good
            } else if (kind >= 9 && kind < 11) {
               index = Math.max(0, index - 2); // replayed / out-of-order index (signature no longer matches the link)
            }
            message = new PlayerChatMessage(new SignedMessageLink(index, p.key.id, p.sessionId), sig, body, null, FilterMask.PASS_THROUGH);
            if (kind >= 11 && kind < 16) {
               message = message.filter(FilterMask.FULLY_FILTERED);
            } else if (kind >= 16 && kind < 20) {
               FilterMask mask = new FilterMask(content.length());
               mask.setFiltered(1);
               message = message.filter(mask);
            } else if (kind >= 20 && kind < 26) {
               message = message.withUnsignedContent(Component.literal("<styled> " + content));
            }
         }
         deliver(message, p.listed, null, false);
      }

      void deleteChat() throws Exception {
         MessageSignature sig = sent.get(sent.size() - 1 - r.nextInt(Math.min(30, sent.size())));
         MessageSignature.Packed packed = sig.pack(serverCache);
         JsonObject e = new JsonObject();
         e.addProperty("op", "delete_chat");
         if (packed.fullSignature() != null) {
            e.addProperty("signature", hex(packed.fullSignature()));
         } else {
            e.addProperty("id", packed.id());
         }
         // ---- GLUE: ClientPacketListener.handleDeleteChat
         Optional<MessageSignature> signature = packed.unpack(clientCache);
         JsonObject x = new JsonObject();
         if (signature.isEmpty()) {
            x.addProperty("outcome", "disconnect:multiplayer.disconnect.invalid_packet");
         } else {
            tracker.ignorePending(signature.get());
            x.addProperty("outcome", "ok");
            x.addProperty("signature", hex(signature.get()));
         }
         e.add("expect", x);
         events.add(e);
      }

      void setKeyPair() throws Exception {
         // ---- GLUE: ClientPacketListener.setKeyPair (LocalChatSession.create uses UUID.randomUUID())
         selfSession = new UUID(r.nextLong() & ~0xF000L | 0x4000L, r.nextLong() & 0x3FFFFFFFFFFFFFFFL | 0x8000000000000000L);
         selfIndex = 0;
         // Each refresh yields a different certificate (new expiry + services signature) for the same RSA key,
         // so `!chatSession.keyPair().equals(keyPair)` holds and a new session is started.
         PlayerKey cert = new PlayerKey();
         cert.id = keys.self.id;
         cert.priv = keys.self.priv;
         cert.pub = keys.self.pub;
         cert.expiresAt = keys.self.expiresAt.plus(Duration.ofHours(keyGeneration++));
         cert.refreshedAfter = cert.expiresAt.minus(Duration.ofHours(8));
         Signature signer = Signature.getInstance("SHA1withRSA");
         signer.initSign(keys.servicesPriv);
         signer.update(Keys.signedPayload(cert.id, cert.expiresAt, cert.pub));
         cert.keySignature = signer.sign();
         encoder = new SignedMessageChain(keys.self.id, selfSession).encoder(Signer.from(keys.self.priv, "SHA256withRSA"));
         RemoteChatSession.Data data = new RemoteChatSession.Data(selfSession, cert.data());
         JsonObject e = new JsonObject();
         e.addProperty("op", "set_key_pair");
         e.addProperty("session_id", selfSession.toString());
         e.addProperty("expires_at", cert.expiresAt.toString());
         e.addProperty("refreshed_after", cert.refreshedAfter.toString());
         e.addProperty("key_signature", hex(cert.keySignature));
         JsonObject x = new JsonObject();
         x.addProperty("packet", hex(encode(ServerboundChatSessionUpdatePacket.STREAM_CODEC, new ServerboundChatSessionUpdatePacket(data))));
         e.add("expect", x);
         events.add(e);
         // real server side: handleChatSessionUpdate -> resetPlayerChatState
         RemoteChatSession session = data.validate(new com.mojang.authlib.GameProfile(keys.self.id, "self"), services);
         serverDecoder = session.createMessageDecoder(keys.self.id);
         // ... which broadcasts a player info update carrying the session
         playerInfo(keys.self.id, cert, selfSession, false);
      }

      JsonObject run() throws Exception {
         JsonObject login = new JsonObject();
         login.addProperty("op", "login");
         login.addProperty("online_mode", signed);
         login.addProperty("enforces_secure_chat", enforces);
         events.add(login);
         playerInfo(keys.self.id, null, null, false);
         for (int i = 0; i < keys.others.size(); i++) {
            Remote p = new Remote();
            p.key = keys.others.get(i);
            p.sessionId = new UUID(0xAAAA0000BBBB4000L + i, 0x8000CCCC0000DDDDL + i);
            p.encoder = new SignedMessageChain(p.key.id, p.sessionId).encoder(Signer.from(p.key.priv, "SHA256withRSA"));
            p.listed = true;
            // others[2] has an expired key (2001); others[3] never sends a session
            p.hasSession = i != 3;
            remotes.add(p);
            if (p.hasSession) {
               playerInfo(p.key.id, p.key, p.sessionId, false);
            } else {
               playerInfo(p.key.id, null, null, false);
            }
         }
         // a sender the client has no PlayerInfo for
         Remote ghost = new Remote();
         ghost.key = new PlayerKey();
         ghost.key.id = UUID.fromString("99999999-8888-4777-a666-555555555555");
         ghost.key.priv = keys.others.get(0).priv;
         ghost.sessionId = new UUID(1L, 2L);
         ghost.encoder = new SignedMessageChain(ghost.key.id, ghost.sessionId).encoder(Signer.from(ghost.key.priv, "SHA256withRSA"));
         ghost.listed = false;
         ghost.hasSession = true;
         remotes.add(ghost);
         if (signed) {
            setKeyPair();
         }
         for (int i = 0; i < steps; i++) {
            if (Boolean.getBoolean("golden.trace")) {
               System.out.println("golden: " + name + " step " + i + " events " + events.size() + " last " + events.get(events.size() - 1));
            }
            if (i == steps / 2) {
               // a long stretch of inbound chat with nothing sent: crosses the "offset > 64" ChatAck threshold
               for (int j = 0; j < 150; j++) {
                  remoteChat();
               }
            }
            int k = r.nextInt(100);
            if (k < 58) {
               remoteChat();
            } else if (k < 62 && lastBroadcast != null) {
               // the same message delivered twice in a row (same signature): tracker.addPending returns false
               boolean known = !lastBroadcastSender.equals(ghost.key.id);
               deliver(lastBroadcast, known, null, false);
            } else if (k < 74) {
               selfChat();
            } else if (k < 84) {
               selfCommand();
            } else if (k < 92 && !sent.isEmpty()) {
               deleteChat();
            } else if (k < 94) {
               // a player's session is replaced (fresh chain) or dropped / fails validation
               Remote p = remotes.get(r.nextInt(keys.others.size()));
               int what = r.nextInt(4);
               if (what == 0) {
                  p.hasSession = false;
                  playerInfo(p.key.id, null, null, false);
               } else if (what == 1) {
                  p.hasSession = false;
                  playerInfo(p.key.id, p.key, p.sessionId, true);
               } else {
                  p.hasSession = true;
                  p.sessionId = new UUID(r.nextLong(), r.nextLong());
                  p.index = 0;
                  p.encoder = new SignedMessageChain(p.key.id, p.sessionId).encoder(Signer.from(p.key.priv, "SHA256withRSA"));
                  playerInfo(p.key.id, p.key, p.sessionId, false);
               }
            } else if (k < 95 && signed && i > 50) {
               setKeyPair(); // key refresh: a new session + chain mid-connection
            } else if (k < 97) {
               // GLUE: handleConfigurationStart -> sendChatAcknowledgement (state is kept here; the sim just checks the ack)
               int offset = tracker.getAndClearOffset();
               JsonObject e = new JsonObject();
               e.addProperty("op", "flush_ack");
               JsonObject x = new JsonObject();
               if (offset > 0) {
                  if (serverChecks) {
                     serverValidator.applyOffset(offset);
                  }
                  x.addProperty("ack", offset);
               } else {
                  x.add("ack", JsonNull.INSTANCE);
               }
               e.add("expect", x);
               events.add(e);
            } else {
               remoteChat();
            }
         }
         // endings: a packed id the client cannot resolve, then a wrong global index
         Remote p = remotes.get(0);
         SignedMessageBody body = new SignedMessageBody("tail", Instant.ofEpochMilli(clock), 5L, LastSeenMessages.EMPTY);
         PlayerChatMessage tail = new PlayerChatMessage(new SignedMessageLink(p.index++, p.key.id, p.sessionId), p.hasSession ? p.encoder.pack(body) : null, body, null, FilterMask.PASS_THROUGH);
         deliver(tail, true, null, true);
         JsonObject del = new JsonObject();
         del.addProperty("op", "delete_chat");
         del.addProperty("id", 127);
         JsonObject dx = new JsonObject();
         dx.addProperty("outcome", clientCache.unpack(127) == null ? "disconnect:multiplayer.disconnect.invalid_packet" : "ok");
         if (clientCache.unpack(127) != null) {
            dx.addProperty("signature", hex(clientCache.unpack(127)));
            tracker.ignorePending(clientCache.unpack(127));
         }
         del.add("expect", dx);
         events.add(del);
         deliver(tail, true, serverNextChatIndex + 3, false);

         JsonObject o = new JsonObject();
         o.addProperty("name", name);
         o.addProperty("profile_id", keys.self.id.toString());
         o.addProperty("enforces_secure_chat", enforces);
         o.addProperty("signed", signed);
         o.add("events", events);
         return o;
      }
   }
}
