# Native MinikWM assets

These are real font outlines, software-rasterized fonts, optional photographs and original
procedural artwork, not Apple fonts, icons, branding or wallpaper. No runtime
font parser is needed for the UI atlases; the optional browser outline faces use
Minik's bounded TrueType parser. Native MWP1/MWP2 image decoding is bounded.
Minik's geometric dock icons and default gradient are original code.

## Inter

`inter-gray.bin` is an ASCII grayscale coverage atlas and proportional advances
from official Inter Variable, default Regular weight, rasterized at 16px with
Pillow 13.0.0, packed to 4-bit coverage (16 genuine grayscale levels).
Copyright 2016 The Inter Project Authors; SIL Open Font License
1.1, included in `INTER-LICENSE`. No endorsement is implied.

Source: <https://raw.githubusercontent.com/rsms/inter/master/docs/font-files/InterVariable.ttf>

Source SHA256: `4989b125924991b90d05b2d16e0e388c48f7d5bb8b30539bbf9c755278d0ccaf`

Atlas SHA256: `51f3ffc19d960036df6cefbfb5de5202cb79bfad3798265692183c037cc79cd6`

## Monospace

`mono-gray.bin` contains ASCII grayscale coverage from DejaVu Sans Mono 2.37,
at 8, 12, 16, 24 and 32px, packed to 4-bit coverage. The cached `minik-storage-dev` image supplies
`/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf`. The complete Debian/upstream
copyright and permissive Bitstream Vera license are included in
`DEJAVU-LICENSE`; DejaVu changes are public domain. No reserved Bitstream/Vera
font name is used for the raster atlas.

Source: <https://dejavu-fonts.github.io/>

Source SHA256: `0f5db4f1749979d961019838b160bec74abdf7f9eca69553fe1aa856bbff49a4`

Atlas SHA256: `12c9cb28f9dc1f30b41f1e45ba4a85f0b1c1ef6afc2d55e68abcf56a8d894d0e`

`latin-gray.bin` is a 21060-byte supplement from the same DejaVu Sans Mono
source/hash and `DEJAVU-LICENSE`, rasterized at8/12/16/24/32px with cached
ImageMagick/FreeType by `tools/generate-latin-font.py`. It covers Spanish accents
and selected punctuation declared in `ui::LATIN_CHARACTERS`, not general Unicode.
Coverage is packed high-nibble first as above. Scale2 uses genuine physical
rasters through32px; larger Latin characters resample the corresponding logical
raster rather than adding an unbounded font cache. The existing independently
rasterized48/64px ASCII resources remain unchanged.

Supplement SHA256: `f6b80d6cdd1654efbdd7e58444cb5cd3724e6022d518b24e9910590028db1578`

Reproduce offline with cached ImageMagick and the licensed source:

```sh
python3 tools/generate-latin-font.py --out apps/assets/latin-gray.bin
```

## Browser fallback outline faces

`browser-sans.ttf`, `browser-sans-bold.ttf`, `browser-serif.ttf` and
`browser-serif-bold.ttf` are subsets of DejaVu Sans/Sans Bold/Serif/Serif Bold
2.37. The cached `minik-storage-dev` image supplies the originals in
`/usr/share/fonts/truetype/dejavu/`. `DEJAVU-LICENSE` applies to all four;
the modified fonts retain DejaVu names, not reserved Bitstream/Vera names.
`browser-fonts.json` records source and subset hashes, sizes and coverage.

These are real proportional fallback outlines, not exact Arial, Times or SF
substitutes. General Latin, Greek, Cyrillic and selected punctuation are retained
(U+0020–052F and U+2000–22FF). CJK, Indic and complex-script shaping are not
provided. Each face stays below the existing 512KiB font limit; fonts are runtime
disk resources, not extra native ELF BSS. They share the existing eight face
slots and bounded glyph cache with downloaded web fonts.

Use `tools/generate-browser-fonts.py --source SOURCE_DIRECTORY --out apps/assets`
with the four originals and `tools/requirements-web-equivalence.txt` to reproduce
the subsets. Stage the four `.ttf` files at `/data/` in a rich-profile installation;
`css-browser-native.py --fallback-fonts apps/assets` does this on its isolated
proof disk. Missing resources are diagnosed and leave the existing atlas fallback.

## Photograph

`earthrise.mwp` is a cropped/downsampled RGB565 rendition of NASA Apollo 8
photograph AS08-14-2383, Earthrise, December 24, 1968. Credit: NASA.
This United States government photograph is public domain in the United
States; NASA's educational/informational media-use guidance permits this
educational operating-system use. No NASA logo or endorsement is included.

Source: <https://images-assets.nasa.gov/image/as08-14-2383/as08-14-2383~orig.jpg>

Usage guidance: <https://www.nasa.gov/nasa-brand-center/images-and-media/>

Source SHA256: `4b1484e9bb55652e30a56c03c27141938885a09e4b3c0bcabb8841e1e94ed9d9`

Native file SHA256: `0c6157ceb8f2713610910a1aa1cc979f8b05a344258d1bbb5eb676ca84903312`

## Reproduce offline

On an asset-conversion host with Pillow, supply the source files above:

```sh
python3 tools/ui-assets.py inter InterVariable.ttf apps/assets/inter-gray.bin
python3 tools/ui-assets.py font DejaVuSansMono.ttf apps/assets/mono-gray.bin
python3 tools/ui-assets.py wallpaper earthrise.jpg apps/assets/earthrise.mwp
```

Normal native builds need neither Pillow nor network access. Font atlases
contain printable ASCII only, apart from the bounded Latin supplement above.
Original atlas storage is 96,045 bytes
(76,950 monospace + 19,095 Inter including advances). Each coverage byte packs
two pixels, high nibble first; drawing expands a nibble by multiplication by 17.
Wallpaper is 320x200 (128,008 bytes); native rendering scales
this photograph to the actual display using bounded nearest-neighbor sampling.
The native format is `MWP1`, little-endian u16 width/height, followed by exactly
width*height little-endian RGB565 pixels. Runtime disk loading accepts at most
320x200, rejects invalid/truncated/trailing data, and streams in 4096-byte reads.
Keep these notices and both font licenses with redistributed native assets.

## Physical-scale additions

`inter-gray-32.bin` rasterizes the same licensed/source-hash Inter Variable
Regular outlines directly at32px (40x40 ASCII coverage tiles), not enlarged
16px bitmap pixels. SHA256:
`14b48478fd00a3adc895708cb11052905bdc14fc7b381ffeed5021d40be644ad`.
It is76000bytes, using the original16px logical advances for scale2 layout.

`mono-large.bin` independently rasterizes the same DejaVu Sans Mono source at
48px (29x60) and64px (39x80); it is a230850-byte optional disk resource, not
embedded additional ELF BSS. SHA256:
`e678a49b363d1bd5368e32ed16fa7b82822f42ba774c96afab19c6bd5bdaa94c`.

`dusk-2560.mwp` is original procedural landscape artwork generated by
`tools/ui-assets.py landscape - OUTPUT`, not an acquired or claimed high-res
photograph. Its native2560x1600 RGB565 pixels are losslessly row-RLE encoded
after procedural rasterization; file size85836bytes. SHA256:
`a2bbc0c8fcef220faea75d1050bf9c371bb86848ec8d8c062441346ae988e8f3`.
MWP2 starts with magic, u16 width/height, then height+1 little-endian u32 absolute
row offsets and row-local `(u16 count,u16 RGB565)` runs. Every row must sum to
the exact width. The decoder validates all offsets, nonzero runs and exact EOF.
Only one decoded2560-pixel scanline is resident. This does not improve the
old photograph; that independently credited disk option remains intact.

Reproduce additions with the same licensed source fonts and Pillow:

```sh
python3 tools/ui-assets.py inter2 InterVariable.ttf apps/assets/inter-gray-32.bin
python3 tools/ui-assets.py fontlarge DejaVuSansMono.ttf apps/assets/mono-large.bin
python3 tools/ui-assets.py landscape - apps/assets/dusk-2560.mwp
```
