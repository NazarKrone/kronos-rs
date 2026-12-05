# Fixtures

Six small files used by the unit tests. Read only, no key was used.

| File | What it is |
|---|---|
| `meta.trimmed.json` | 7 of the 235 perp assets of `{"type":"meta"}`, in the server's order. |
| `allMids.trimmed.json` | A few mid prices of `{"type":"allMids"}`. |
| `error.badaddr.422.txt` | The plain text body of the HTTP 422 answer to a malformed address. |
| `userRole.agent.json` | Hand-made in the shape of Hyperliquid's docs: an API wallet of Hyperliquid's public HLP vault. |
| `userRole.missing.json` | Hand-made: an address Hyperliquid has no record of. |
| `userRole.user.json` | Hand-made: a main wallet. |

Source of the fetched files (meta, allMids, the 422 text): `POST https://api.hyperliquid.xyz/info`, fetched on 2026-12-04.

The only address in these files is Hyperliquid's public HLP vault, `0xdfc24b077bc1425ad1dea75bcb6f8158e10df303`, a protocol vault and not a person.

All numbers are strings except `maxLeverage`, `marginTableId` and `szDecimals`.
