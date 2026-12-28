#!/usr/bin/env python3
"""Test the actual WOFF2 allocator in the existing Linux native toolchain."""
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def main():
    (ROOT / "build").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="font-arena-", dir=ROOT / "build") as directory:
        source = Path(directory) / "checks.c"
        source.write_text(
            "#include <assert.h>\n"
            f'#include "{ROOT / "apps/font/woff2.c"}"\n' + """
int main(void) {
 uint8_t bytes[8192] __attribute__((aligned(16)));
 font_arena arena={.bytes=bytes,.capacity=sizeof(bytes)};
 struct FT_MemoryRec_ memory={&arena,font_alloc,font_free,font_realloc};
 void *a=font_alloc(&memory,128),*b=font_alloc(&memory,128),*c=font_alloc(&memory,128);
 assert(a && b && c); memset(c,0x5a,128);
 font_free(&memory,b);
 void *d=font_alloc(&memory,64); assert(d==b);
 font_free(&memory,d);font_free(&memory,a);
 void *e=font_alloc(&memory,250); assert(e==a);
 for(size_t i=0;i<128;i++) assert(((uint8_t *)c)[i]==0x5a);
 font_free(&memory,e);font_free(&memory,c);assert(arena.used==0 && !arena.failed);
 a=font_alloc(&memory,200);memset(a,0xa5,200);
 b=font_realloc(&memory,200,600,a);assert(b && b!=a);
 for(size_t i=0;i<200;i++) assert(((uint8_t *)b)[i]==0xa5);
 assert(font_realloc(&memory,600,100,b)==b);
 font_free(&memory,b);assert(arena.used==0 && arena.peak<=arena.capacity);
 assert(!font_alloc(&memory,9000) && arena.failed==1);
 arena=(font_arena){.bytes=bytes,.capacity=sizeof(bytes)};
 a=font_alloc(&memory,100);
 font_free(&memory,(uint8_t *)a+1);assert(arena.failed==2);
 arena=(font_arena){.bytes=bytes,.capacity=sizeof(bytes),.steps=16*1024*1024};
 assert(!font_alloc(&memory,100) && arena.failed==2);
 arena=(font_arena){.bytes=bytes,.capacity=sizeof(bytes)};
 a=font_alloc(&memory,100);
 assert(!font_realloc(&memory,1000,200,a) && arena.failed==2);
 return 0;
}
""")
        binary = Path(directory) / "checks"
        subprocess.run([
            "cc", "-std=c11", "-O1", "-ffunction-sections", "-fdata-sections",
            "-DFT2_BUILD_LIBRARY", "-DFT_CONFIG_OPTION_USE_BROTLI", "-Iapps/font/vendor/freetype/include",
            "-Iapps/font/vendor/brotli/c/include", str(source),
            "-Wl,--gc-sections", "-o", str(binary),
        ], cwd=ROOT, check=True)
        subprocess.run([str(binary)], check=True)
        print("PASS WOFF2 allocator reuse/coalescing/realloc/bounds/work limit")


if __name__ == "__main__":
    main()
