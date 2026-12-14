// Reference for crates/driver/src/resolve.rs: vanilla's ServerAddress parsing (Guava HostAndPort),
// IDN.toASCII, and patchy's BlockedServers, run on the real classes.
//   java -cp guava.jar:patchy.jar AddressRef.java < inputs > golden.tsv
// Input lines: "addr<TAB>text" or "block<TAB>pattern1,pattern2,...<TAB>host". Output: the input
// line, then a TAB and the result ("host|port|asciiHost" or "true"/"false").
import com.google.common.hash.Hashing;
import com.google.common.net.HostAndPort;
import com.mojang.patchy.BlockedServers;
import java.io.*;
import java.net.IDN;
import java.nio.charset.StandardCharsets;
import java.util.*;

public class AddressRef {
    public static void main(String[] a) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        PrintStream out = new PrintStream(System.out, true, StandardCharsets.UTF_8);
        String line;
        while ((line = in.readLine()) != null) {
            String[] f = line.split("\t", -1);
            String r;
            if (f[0].equals("addr")) {
                String host; int port;
                try {
                    HostAndPort hp = HostAndPort.fromString(f[1]).withDefaultPort(25565);
                    if (hp.getHost().isEmpty()) { host = "server.invalid"; port = 25565; } else { host = hp.getHost(); port = hp.getPort(); }
                } catch (IllegalArgumentException e) { host = "server.invalid"; port = 25565; }
                String ascii;
                try { ascii = IDN.toASCII(host); } catch (IllegalArgumentException e) { ascii = ""; }
                r = host + "|" + port + "|" + ascii;
            } else {
                List<String> hashes = new ArrayList<>();
                for (String p : f[1].split(",")) hashes.add(Hashing.sha1().hashBytes(p.toLowerCase().getBytes(StandardCharsets.ISO_8859_1)).toString());
                r = String.valueOf(new BlockedServers(hashes).test(f[2]));
            }
            out.println(line + "\t" + r);
        }
    }
}
