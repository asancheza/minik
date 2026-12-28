"""Enable Ghostty's genuine memory graphics API with native clock/wait operations."""
import hashlib
import shutil


def stage_ghostty(root, stage):
    ghostty = stage / "vendor/libghostty-vt"
    def edit(path, old, new):
        file = ghostty / path
        text = file.read_text()
        if text.count(old) != 1:
            raise ValueError(f"native Ghostty seam changed: {path}: {old!r}")
        file.write_text(text.replace(old, new))
    edit("src/build/GhosttyLibVt.zig", "    lib.installHeadersDirectory(",
         "    if (target.result.os.tag == .freestanding and target.result.cpu.arch == .x86_64) {\n"
         "        lib.link_function_sections = true;\n"
         "        lib.link_data_sections = true;\n"
         "        lib.root_module.strip = false;\n"
         "    }\n"
         "    lib.installHeadersDirectory(")
    edit("src/build/Config.zig", "vt_features: TerminalBuildOptions.Features = .{},",
         "vt_features: TerminalBuildOptions.Features = .{},\nnative_minik: bool = false,")
    edit("src/build/Config.zig", "    config.emit_lib_vt = emit_lib_vt;",
         '    config.emit_lib_vt = emit_lib_vt;\n'
         '    config.native_minik = b.option(bool, "minik-native", "Native Minik runtime") orelse false;')
    edit("src/build/Config.zig", "        .artifact = artifact,",
         "        .artifact = artifact,\n        .native_minik = self.native_minik,")
    edit("src/terminal/build_options.zig", "    artifact: Artifact,",
         "    artifact: Artifact,\n    native_minik: bool = false,")
    edit("src/terminal/build_options.zig",
         "        if (target.os.tag == .freestanding) return false;",
         "        if (target.os.tag == .freestanding and !self.native_minik) return false;")
    edit("src/terminal/build_options.zig",
         '        opts.addOption(Artifact, "artifact", self.artifact);',
         '        opts.addOption(Artifact, "artifact", self.artifact);\n'
         '        opts.addOption(bool, "native_minik", self.native_minik);')
    edit("src/lib/TinyIo.zig",
         "const vtable: Io.VTable = if (!supported) std.Io.failing.vtable.* else .{",
         'const vtable: Io.VTable = if (@import("terminal_options").native_minik)\n'
         '    @import("tinyio/minik.zig").vtable()\n'
         'else if (!supported) std.Io.failing.vtable.* else .{')
    edit("src/terminal/apc/glyph/request.zig",
         """            var data_stack = std.heap.stackFallback(
                max_payload_size,""",
         """            var data_stack = std.heap.stackFallback(
                if (@import("terminal_options").native_minik) 0 else max_payload_size,""")
    edit("src/terminal/kitty/graphics_image.zig",
         "        const abs_buf = try alloc.alloc(u8, std.fs.max_path_bytes);",
         "        const abs_buf = try alloc.alloc(u8, if (comptime @import(\"terminal_options\").native_minik) 128 else std.fs.max_path_bytes);")
    file = ghostty / "src/terminal/kitty/graphics_image.zig"
    text = file.read_text()
    start = text.index("    fn decompressZlib(")
    body = text.index(" !void {", start) + len(" !void {")
    end = text.index("\n    }\n", body)
    original = text[body:end]
    seam = """        var buf: [std.compress.flate.max_window_len]u8 = undefined;
        var reader: std.Io.Reader = .fixed(self.data.items);
        var stream: std.compress.flate.Decompress = .init(&reader, .zlib, &buf);"""
    if original.count(seam) != 1:
        raise ValueError("native Ghostty decompression storage seam changed")
    native = original.replace(seam, """        const Storage = struct {
            buf: [std.compress.flate.max_window_len]u8,
            stream: std.compress.flate.Decompress,
        };
        const storage = try alloc.create(Storage);
        defer alloc.destroy(storage);
        var reader: std.Io.Reader = .fixed(self.data.items);
        storage.stream = .init(&reader, .zlib, &storage.buf);
        const stream = &storage.stream;""")
    text = (text[:start] + "    noinline fn decompressZlibMinik(self: *LoadingImage, alloc: Allocator) !void {\n"
            + native + "\n    }\n" + text[start:body]
            + '\n        if (comptime @import("terminal_options").native_minik) {\n'
            + "            return self.decompressZlibMinik(alloc);\n"
            + "\n        } else {\n" + original + "\n        }" + text[end:])
    start = text.index("    fn readFile(")
    body = text.index("    ) !void {", start) + len("    ) !void {")
    end = text.index("\n    }\n", body)
    text = (text[:body] + """
        if (comptime @import("terminal_options").native_minik) {
            log.warn("native Minik does not support Kitty file transmission; use inline data", .{});
            return error.InvalidData;
        } else {
""" + text[body:end] + "\n        }" + text[end:])
    file.write_text(text)
    shutil.copyfile(root / "ports/herdr-native/ghostty_tiny_io.zig", ghostty / "src/lib/tinyio/minik.zig")
    shutil.copyfile(root / "ports/herdr-native/ghostty_io.rs", stage / "src/minik/ghostty_io.rs")
    file = stage / "src/minik.rs"
    file.write_text(file.read_text() + "pub(crate) mod ghostty_io;\n")
    file = stage / "crates/ghostty-vt/build.rs"
    text = file.read_text()
    seam = '    if target.ends_with("windows-msvc") {'
    if text.count(seam) != 1:
        raise ValueError("native Ghostty build invocation changed")
    file.write_text(text.replace(seam,
        '    if target == "x86_64-minik" { command.arg("-Dminik-native=true"); }\n' + seam))
    file = stage / "crates/ghostty-vt/src/lib.rs"
    text = file.read_text()
    for name, count in (("terminal_new", 1), ("formatter_terminal_new", 1),
                        ("kitty_graphics_placement_iterator_new", 2), ("render_state_new", 1),
                        ("key_event_new", 1), ("key_encoder_new", 1), ("mouse_event_new", 1),
                        ("mouse_encoder_new", 1), ("render_state_row_iterator_new", 1),
                        ("render_state_row_cells_new", 1)):
        seam = f"ffi::ghostty_{name}(ptr::null(),"
        if text.count(seam) != count:
            raise ValueError(f"native Ghostty allocator seam changed: {name}")
        text = text.replace(seam, f"ffi::ghostty_{name}(minik_allocator(),")
    for name, first in (("formatter_format_alloc", "formatter"), ("free", None)):
        seam = f"ffi::ghostty_{name}({first + ', ' if first else ''}ptr::null(),"
        if text.count(seam) != 1:
            raise ValueError(f"native Ghostty allocated-result seam changed: {name}")
        text = text.replace(seam, f"ffi::ghostty_{name}({first + ', ' if first else ''}minik_allocator(),")
    native_sources = (
        "src/build/Config.zig", "src/build/GhosttyLibVt.zig",
        "src/terminal/build_options.zig", "src/lib/TinyIo.zig",
        "src/lib/tinyio/minik.zig", "src/terminal/kitty/graphics_image.zig",
        "src/terminal/apc/glyph/request.zig",
    )
    fingerprint = hashlib.sha256()
    for path in native_sources:
        fingerprint.update(path.encode() + b"\0")
        fingerprint.update((ghostty / path).read_bytes())
    # Cargo must rebundle the changed native archive even when link-search output is identical.
    file.write_text(text + f'\n#[cfg(target_os = "minik")]\n'
                    f'pub const MINIK_SOURCE_SHA256: &str = "{fingerprint.hexdigest()}";\n' + """
#[cfg(target_os = "minik")]
mod minik_allocator;
fn minik_allocator() -> *const ffi::GhosttyAllocator {
    #[cfg(target_os = "minik")]
    { minik_allocator::get().cast() }
    #[cfg(not(target_os = "minik"))]
    { ptr::null() }
}
""")
    shutil.copyfile(root / "ports/herdr-native/ghostty_allocator.rs",
                    stage / "crates/ghostty-vt/src/minik_allocator.rs")
    file = stage / "crates/ghostty-vt/Cargo.toml"
    file.write_text(file.read_text() + "\n[target.'cfg(target_os = \"minik\")'.dependencies]\n"
                    f'minik-abi = {{ path = "{root / "abi"}" }}\n')
