use std::{env, path::PathBuf, process::Command};

#[path = "media-modern/build.rs"]
mod modern;

fn main() {
    let native = env::var("CARGO_CFG_TARGET_OS").unwrap() == "none";
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    if env::var_os("CARGO_FEATURE_MODERN_MEDIA").is_some() {
        modern::build(&out, native);
    }
    let cc = env::var("MINIK_CC")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let mut command = Command::new(cc);
    command.args([
        "-std=c11",
        "-O2",
        "-fno-strict-aliasing",
        "-ffunction-sections",
        "-fdata-sections",
        "-Wall",
        "-Wextra",
        "-c",
        "media/decoder.c",
        "-o",
    ]);
    command.arg(out.join("decoder.o"));
    if native {
        command.args([
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pie",
            "-mno-red-zone",
            "-mno-avx",
            "-I../user/c/include",
        ]);
    }
    assert!(command.status().expect("compile media decoder").success());
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_media.a"))
        .arg(out.join("decoder.o"))
        .status()
        .expect("archive media decoder")
        .success());
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=minik_media");
    println!("cargo:rerun-if-changed=media");
    println!("cargo:rerun-if-env-changed=MINIK_CC");
    println!("cargo:rerun-if-env-changed=MINIK_AR");
    let cc = env::var("MINIK_CC")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let mut image = Command::new(cc);
    image
        .args([
            "-std=c11",
            "-Os",
            "-fno-strict-aliasing",
            "-ffunction-sections",
            "-fdata-sections",
            "-Wall",
            "-Wextra",
            "-c",
            "image/decoder.c",
            "-o",
        ])
        .arg(out.join("image.o"));
    if native {
        image.args([
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pie",
            "-mno-red-zone",
            "-mno-avx",
            "-I../user/c/include",
        ]);
    }
    assert!(image.status().expect("compile image decoder").success());
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_image.a"))
        .arg(out.join("image.o"))
        .status()
        .expect("archive image decoder")
        .success());
    println!("cargo:rustc-link-lib=static=minik_image");
    println!("cargo:rerun-if-changed=image");
    let cc = env::var("MINIK_CC")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
    let mut font = Command::new(cc);
    font.args([
        "-std=c11",
        "-Os",
        "-ffunction-sections",
        "-fdata-sections",
        "-c",
        "font/decoder.c",
        "-o",
    ])
    .arg(out.join("font.o"));
    if native {
        font.args([
            "-ffreestanding",
            "-fno-builtin",
            "-fno-stack-protector",
            "-fno-pie",
            "-mno-red-zone",
            "-mno-avx",
            "-I../user/c/include",
        ]);
    }
    assert!(font
        .status()
        .expect("compile bounded font inflater")
        .success());
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_font.a"))
        .arg(out.join("font.o"))
        .status()
        .expect("archive font inflater")
        .success());
    println!("cargo:rustc-link-lib=static=minik_font");
    println!("cargo:rerun-if-changed=font");
    if native && env::var_os("CARGO_FEATURE_WEB_FONTS").is_none() {
        return;
    }
    let dictionary = std::fs::read_to_string("font/vendor/brotli/c/common/dictionary.c")
        .expect("Brotli dictionary source");
    let data = dictionary
        .split_once("/* GENERATED CODE START */")
        .expect("dictionary marker")
        .1
        .split_once('{')
        .expect("dictionary opening")
        .1
        .split_once('}')
        .expect("dictionary closing")
        .0;
    let bytes: Vec<u8> = data
        .split(',')
        .map(|value| value.trim().parse::<u8>().expect("dictionary byte"))
        .collect();
    assert_eq!(bytes.len(), 122784);
    std::fs::write(out.join("brotli-dictionary.bin"), bytes)
        .expect("emit optional native decoder data");
    let mut sources = vec![
        PathBuf::from("font/woff2.c"),
        PathBuf::from("font/vendor/freetype/src/sfnt/sfwoff2.c"),
        PathBuf::from("font/vendor/freetype/src/sfnt/woff2tags.c"),
        PathBuf::from("font/vendor/freetype/src/base/ftstream.c"),
        PathBuf::from("font/vendor/freetype/src/base/ftutil.c"),
        PathBuf::from("font/vendor/freetype/src/base/ftcalc.c"),
    ];
    for directory in ["font/vendor/brotli/c/common", "font/vendor/brotli/c/dec"] {
        for entry in std::fs::read_dir(directory).expect("vendored Brotli sources") {
            let path = entry.expect("Brotli source path").path();
            if path.extension().is_some_and(|extension| extension == "c") {
                sources.push(path);
            }
        }
    }
    sources.sort();
    let mut objects = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let object = out.join(format!("woff2-{index}.o"));
        let cc = env::var("MINIK_CC")
            .unwrap_or_else(|_| if native { "x86_64-linux-gnu-gcc" } else { "cc" }.into());
        let mut command = Command::new(cc);
        command
            .args([
                "-std=c11",
                "-Os",
                "-ffunction-sections",
                "-fdata-sections",
                "-DFT2_BUILD_LIBRARY",
                "-DFT_CONFIG_OPTION_USE_BROTLI",
                "-DBROTLI_BUILD_PORTABLE",
                "-Dmalloc=minik_font_no_malloc",
                "-Dfree=minik_font_no_free",
                "-Dqsort=minik_font_qsort",
                "-Ifont/vendor/freetype/include",
                "-Ifont/vendor/brotli/c/include",
                "-c",
            ])
            .arg(source)
            .arg("-o")
            .arg(&object);
        if native {
            command.args([
                "-DBROTLI_EXTERNAL_DICTIONARY_DATA",
                "-ffreestanding",
                "-fno-builtin",
                "-fno-stack-protector",
                "-mno-red-zone",
                "-mno-avx",
                "-I../user/c/include",
            ]);
        }
        assert!(command
            .status()
            .expect("compile bounded WOFF2 decoder")
            .success());
        objects.push(object);
    }
    let ar = env::var("MINIK_AR")
        .unwrap_or_else(|_| if native { "x86_64-linux-gnu-ar" } else { "ar" }.into());
    assert!(Command::new(ar)
        .arg("crs")
        .arg(out.join("libminik_woff2.a"))
        .args(&objects)
        .status()
        .expect("archive WOFF2 decoder")
        .success());
    println!("cargo:rustc-link-lib=static=minik_woff2");
}
