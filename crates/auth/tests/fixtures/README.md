Recorded / representative service responses used by `tests/services.rs`. No real credentials:
every token, code and id below is made up.

* `discovery.json`: the real, public `GET https://discovery.minecraftservices.com/minecraft/client`
  document as served on 2026-11-10 (what authlib 10 / Minecraft 26.3 reads its URLs from).
* `attributes.json`: `GET /player/attributes`, shaped after authlib's `UserAttributesResponse`.
* `msa_*.json`: the Microsoft device-code / Xbox / Minecraft login chain, shaped after Microsoft's
  OAuth documentation and the community-documented Xbox/Minecraft endpoints.

The `/player/certificates` and `/publickeys` bodies come from `golden/data/*.json`, where they are
built around locally generated RSA keys by the Java harness.
