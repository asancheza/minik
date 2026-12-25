# Native MinikWM assets

These are real software-rasterized fonts and a photographic wallpaper, not
Apple fonts, icons, branding or wallpaper. No runtime font parser or image
decoder is needed. Minik's geometric dock icons are original code.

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
contain printable ASCII only. Total atlas storage is 96,045 bytes
(76,950 monospace + 19,095 Inter including advances). Each coverage byte packs
two pixels, high nibble first; drawing expands a nibble by multiplication by 17.
Wallpaper is 320x200 (128,008 bytes); native rendering scales
this photograph to the actual display using bounded nearest-neighbor sampling.
The native format is `MWP1`, little-endian u16 width/height, followed by exactly
width*height little-endian RGB565 pixels. Runtime disk loading accepts at most
320x200, rejects invalid/truncated/trailing data, and streams in 4096-byte reads.
Keep these notices and both font licenses with redistributed native assets.
