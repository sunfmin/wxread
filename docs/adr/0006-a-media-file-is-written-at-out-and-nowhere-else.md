# A media file is written at --out, as the file it is, and nowhere else

`wxread file get <id> --out <path>` and `wxread avatar <id> --out <path>` are the only commands that write, and they write one file: the one `--out` names. An image is decrypted, a sticker fetched and a voice message's SILK read in memory; no temp file is made and nothing is written beside WeChat's files, since a decrypted image outlives the run that made it as surely as a decrypted database would (0003).

The image key is derived from the names of WeChat's kvcomm files and the account's id, without reading WeChat's memory. The formats and the derivation are the pure crate `wxread-media`, checked by Flux and tested on their own (0002).

A file WeChat does not hold (it holds only a thumbnail, never downloaded the file, or cleared it) is an answer, exit 0: `{"missing": true, "thumbnail", "fix"}`, the fix what makes WeChat fetch it (open the message in WeChat). When WeChat holds the thumbnail, it is written at `--out` in the file's place and answered under `thumbnail`: the most WeChat holds is the most an agent can see, and `missing` says it is not the file. An agent working through a chat would otherwise stop at the first image WeChat never downloaded.

## Consequences

- A file in a format of WeChat's own (an image's wxgf, a voice message's SILK) is written unconverted; `wxread voice` is what decodes a voice message (0007).
- `wxread messages` says a sticker's file is there when the message names its CDN address, since telling more would mean fetching it.
- A sticker needs the network; one WeChat's CDN no longer serves is missing, since the copy WeChat caches is sealed under a key nobody has read.
