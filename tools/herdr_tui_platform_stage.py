"""Select portable algorithms and native descriptor bridges in the original TUI."""
import shutil


def stage_platform(root, stage):
    source = stage / "src"
    def edit(path, old, new, count=1):
        file = source / path
        text = file.read_text()
        if text.count(old) != count:
            raise ValueError(f"TUI platform seam changed: {path}: {old!r}")
        file.write_text(text.replace(old, new))

    for path in ("pty/backend.rs", "pty/actor.rs"):
        file = source / path
        file.write_text(file.read_text().replace("#[cfg(windows)]", '#[cfg(any(windows, target_os = "minik"))]'))
    for old in ("                #[cfg(windows)]\n                return actor.queue_user_input_submission",
                "                #[cfg(windows)]\n                master: spawned.master",
                "            #[cfg(windows)]\n            PaneRuntimeIo::Actor(_) =>"):
        edit("pane.rs", old, old.replace("#[cfg(windows)]", '#[cfg(any(windows, target_os = "minik"))]'))
    for path in ("client/attach.rs", "client/startup.rs", "client/state.rs", "client/mod.rs",
                 "client/events.rs", "client/input.rs", "client/handshake.rs",
                 "client/terminal_geometry.rs", "client/terminal_setup.rs", "raw_input.rs",
                 "client/clipboard_images.rs", "client/endpoint/supervisor.rs",
                 "client/shell/graphics.rs", "client/shell/state.rs", "client/shell/input.rs",
                 "kitty_graphics.rs", "kitty_graphics/surface.rs", "input/mouse.rs",
                 "server/client_transport.rs"):
        file = source / path
        file.write_text(file.read_text().replace("#[cfg(unix)]", '#[cfg(any(unix, target_os = "minik"))]')
                        .replace("#[cfg(not(unix))]", '#[cfg(not(any(unix, target_os = "minik")))]')
                        .replace("#[cfg(any(unix, test))]", '#[cfg(any(unix, test, target_os = "minik"))]'))
    file = source / "client/mod.rs"
    text = file.read_text()
    start = text.index("                    ServerMessage::GraphicsFile {")
    end = text.index("                    ServerMessage::GraphicsTransmissionRetired {", start)
    segment = text[start:end].replace('#[cfg(any(unix, target_os = "minik"))]', '#[cfg(unix)]')
    segment = segment.replace('                        #[cfg(not(any(unix, target_os = "minik")))]',
                             """                        #[cfg(target_os = "minik")]
                        {
                            warn!("file-backed Kitty transmission is unsupported by the native terminal");
                            write_stream.send_to(&endpoint_id, &ClientMessage::GraphicsTransmissionResult {
                                transfer_id, image_id, success: false,
                            });
                        }
                        #[cfg(not(any(unix, target_os = "minik")))]""")
    file.write_text(text[:start] + segment + text[end:])
    edit("checksum.rs", "    let mut buffer = [0u8; 64 * 1024];",
         '    let mut buffer = [0u8; if cfg!(target_os = "minik") { 4096 } else { 64 * 1024 }];')
    edit("platform/client_state.rs",
         "    std::fs::File::open(path)?.sync_all()",
         '    #[cfg(target_os = "minik")]\n'
         '    return crate::minik::files::sync_directory(path);\n'
         '    #[cfg(not(target_os = "minik"))]\n'
         '    std::fs::File::open(path)?.sync_all()')
    native = source / "minik"
    native.mkdir()
    for name in ("native", "files", "reactor", "async_process", "observation"):
        shutil.copyfile(root / f"ports/herdr-native/{name}.rs", native / f"{name}.rs")
    file = native / "native.rs"
    file.write_text(file.read_text().replace("pub(super)", "pub(crate)"))
    (source / "minik.rs").write_text(
        "pub(crate) mod native;\npub(crate) mod files;\npub(crate) mod reactor;\n"
        "pub(crate) mod async_process;\npub(crate) mod observation;\n")
    file = native / "async_process.rs"
    file.write_text(file.read_text() + """
impl From<std::process::Command> for Command {
    fn from(inner: std::process::Command) -> Self { Self { inner, kill_on_drop: true } }
}
""")
    edit("minik/async_process.rs", """        if let Err(error) = call(abi::PROCESS_SIGNAL, (-i64::from(self.0)) as u64, signal, 0)
            && error.raw_os_error() != Some(abi::NO_PROCESS as i32)
        {
            eprintln!("native exec group signal failed: {error}");
        }""", """        if let Err(error) = call(abi::PROCESS_SIGNAL, (-i64::from(self.0)) as u64, signal, 0) {
            if error.raw_os_error() != Some(abi::NO_PROCESS as i32) {
                eprintln!("native exec group signal failed: {error}");
            }
        }""")
    file = source / "app/tab_bar_status.rs"
    file.write_text(file.read_text().replace("tokio::process::", "native_process::") +
                    '\n#[cfg(not(target_os = "minik"))]\nuse tokio::process as native_process;\n'
                    '#[cfg(target_os = "minik")]\nuse crate::minik::async_process as native_process;\n')
    file = source / "platform/fallback.rs"
    file.write_text(file.read_text().replace("tokio::process::", "native_process::") +
                    '\n#[cfg(not(target_os = "minik"))]\nuse tokio::process as native_process;\n'
                    '#[cfg(target_os = "minik")]\nuse crate::minik::async_process as native_process;\n')
    text = file.read_text()
    for name in ("process_exists", "process_start_token", "process_cwd", "live_pane_process_group",
                 "session_processes", "foreground_process_group_id", "foreground_group_leader_job",
                 "foreground_job", "available_pane_shell", "signal_processes",
                 "detach_server_daemon_command", "current_process_is_detached_server_daemon",
                 "hostname", "local_datetime", "status_commands_supported", "configure_status_command",
                 "set_default_plugin_pane_pwd", "interactive_shell_command",
                 "detached_custom_command_process_platform"):
        import re
        text, count = re.subn(rf"(?m)^(pub(?:\(crate\))? fn {name}\b)", '#[cfg(not(target_os = "minik"))]\n\\1', text)
        if count != 1:
            raise ValueError(f"TUI native observation seam changed: {name}")
    text = text.replace("pub(crate) struct StatusCommandGuard;", '#[cfg(not(target_os = "minik"))]\npub(crate) struct StatusCommandGuard;')
    text = text.replace("impl StatusCommandGuard {", '#[cfg(not(target_os = "minik"))]\nimpl StatusCommandGuard {')
    file.write_text(text)
    edit("main.rs", "mod platform;", 'mod platform;\n#[cfg(target_os = "minik")]\nmod minik;')
    for path, signature in (
        ("server/autodetect.rs", "pub fn auto_detect_launch("),
        ("server/headless/bootstrap.rs", "pub fn run_server("),
        ("remote/attach.rs", "pub(crate) fn run_remote("),
    ):
        edit(path, signature, '#[cfg_attr(target_os = "minik", inline(never))]\n' + signature)
    edit("server/autodetect.rs",
         "const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(15);",
         'const SERVER_READY_TIMEOUT: Duration = Duration::from_secs(\n'
         '    if cfg!(target_os = "minik") { 120 } else { 15 },\n'
         ');')
    file = source / "server/headless/bootstrap.rs"
    text = file.read_text()
    seam = "    let loaded_config = config::Config::load();\n"
    start = text.index(seam) + len(seam)
    end = text.index("\nfn seed_startup_workspace_if_empty(")
    body = text[start:end].rstrip()
    if not body.endswith("}") or body.count("let result = rt.block_on(async {") != 1:
        raise ValueError("TUI native server runtime seam changed")
    body = body[:-1].rstrip()
    runtime_start = body.index("    let result = rt.block_on(async {\n")
    startup_start = runtime_start + len("    let result = rt.block_on(async {\n")
    startup_end = body.index("        server.run().await\n", startup_start)
    tail = "        server.run().await\n    });"
    if body.count(tail) != 1:
        raise ValueError("TUI native server initialization seam changed")
    startup = body[startup_start:startup_end]
    app_end = startup.index("        // Create the headless server.\n")
    app_startup = startup[:app_end]
    if app_startup.count("            event_hub,\n") != 1:
        raise ValueError("TUI native preloaded manifest handoff seam changed")
    app_startup = app_startup.replace(
        "            event_hub,\n",
        "            event_hub,\n            agent_manifest_summaries,\n",
    )
    server_startup = startup[app_end:]
    if server_startup.count("            app,\n") != 1:
        raise ValueError("TUI native boxed App handoff seam changed")
    server_startup = server_startup.replace("            app,\n", "            *app,\n")
    native_prefix = body[:runtime_start].replace(
        "    let rt = tokio::runtime::Builder::new_multi_thread()",
        '    debug!("native API accept thread started");\n'
        "    let rt = tokio::runtime::Builder::new_multi_thread()",
    )
    app_startup = app_startup.replace(
        "        seed_startup_workspace_if_empty(&mut app);",
        '        debug!("native App constructed");',
    ).replace("let mut app = app::App::try_new(", "let app = app::App::try_new(")
    native_body = native_prefix + """    debug!("native Tokio runtime constructed");
    let result = {
        let runtime_context = rt.enter();
        let agent_manifest_summaries = crate::detect::manifest::reload_manifests();
        debug!("native manifests loaded");
        let server = initialize_server_minik(
            loaded_config, api_rx, event_hub, api_tx, _api_server, server_stop,
            agent_manifest_summaries,
        );
        drop(runtime_context);
        match server {
            Ok(mut server) => rt.block_on(Box::pin(server.run())),
            Err(error) => Err(error),
        }
    };""" + body[startup_end + len(tail):]
    file.write_text(text[:start] +
        '    #[cfg(target_os = "minik")]\n'
        '    return run_server_runtime_minik(&loaded_config);\n'
        '    #[cfg(not(target_os = "minik"))]\n    {\n' + body + '\n    }\n}\n\n'
        '#[cfg(target_os = "minik")]\n#[inline(never)]\n'
        'fn run_server_runtime_minik(loaded_config: &config::LoadedConfig) -> io::Result<()> {\n'
        + native_body + '\n}\n\n'
        '#[cfg(target_os = "minik")]\n#[inline(never)]\n'
        'fn initialize_server_minik(\n'
        '    loaded_config: &config::LoadedConfig,\n'
        '    api_rx: tokio::sync::mpsc::UnboundedReceiver<crate::api::ApiRequestMessage>,\n'
        '    event_hub: api::EventHub,\n'
        '    api_tx: api::ApiRequestSender,\n'
        '    _api_server: api::ServerHandle,\n'
        '    server_stop: crate::server::shutdown::ServerStop,\n'
        '    agent_manifest_summaries: Vec<crate::detect::manifest::AgentManifestSummary>,\n'
        ') -> io::Result<Box<HeadlessServer>> {\n'
        '    let mut app = initialize_app_minik(loaded_config, api_rx, event_hub, agent_manifest_summaries)?;\n'
        '    debug!("native App initialized");\n'
        '    seed_startup_workspace_if_empty(&mut app);\n'
        '    finish_server_minik(app, loaded_config, api_tx, _api_server, server_stop)\n'
        '}\n\n'
        '#[cfg(target_os = "minik")]\n#[inline(never)]\n'
        'fn initialize_app_minik(\n'
        '    loaded_config: &config::LoadedConfig,\n'
        '    api_rx: tokio::sync::mpsc::UnboundedReceiver<crate::api::ApiRequestMessage>,\n'
        '    event_hub: api::EventHub,\n'
        '    agent_manifest_summaries: Vec<crate::detect::manifest::AgentManifestSummary>,\n'
        ') -> io::Result<Box<app::App>> {\n'
        + '        debug!("native App construction starting");\n'
        + app_startup + '        Ok(Box::new(app))\n}\n\n'
        '#[cfg(target_os = "minik")]\n#[inline(never)]\n'
        'fn finish_server_minik(\n'
        '    app: Box<app::App>,\n'
        '    loaded_config: &config::LoadedConfig,\n'
        '    api_tx: api::ApiRequestSender,\n'
        '    _api_server: api::ServerHandle,\n'
        '    server_stop: crate::server::shutdown::ServerStop,\n'
        ') -> io::Result<Box<HeadlessServer>> {\n'
        + server_startup + '        Ok(Box::new(server))\n}\n' + text[end:])
    edit("server/headless/bootstrap.rs", "fn seed_startup_workspace_if_empty(",
         '#[cfg_attr(target_os = "minik", inline(never))]\nfn seed_startup_workspace_if_empty(')
    file = source / "client/mod.rs"
    text = file.read_text()
    start = text.index("fn run_client_with_mode(")
    body = text.index("    init_logging();", start)
    split = text.index("    // Install a panic hook", body)
    end = text.index("\n// This guards server-supplied paths", split)
    signature = text[start:body]
    prepare = text[body:split]
    run = text[split:end]
    future_start = run.index("    let result = rt.block_on(async {\n")
    future_end = run.index("\n    // Restore the terminal", future_start)
    run = (run[:future_start]
           + "    let future = client_future_minik(&mut startup, should_quit);\n"
           + "    let result = rt.block_on(future);\n"
           + run[future_end:])
    run = run.replace("terminal_guard.", "startup.terminal_guard.")
    file.write_text(text[:start] + '#[cfg(not(target_os = "minik"))]\n'
                    + text[start:end] + """
#[cfg(target_os = "minik")]
#[inline(never)]
""" + signature + """    let startup = prepare_client_minik(attach_request, attach_escape, log_message)?;
    run_prepared_client_minik(startup)
}

#[cfg(target_os = "minik")]
struct ClientStartupMinik {
    initial: Option<(LocalStream, handshake::HandshakeResult)>,
    endpoint_catalog: Option<endpoint::EndpointCatalog>,
    geometry: (u16, u16, u32, u32, bool),
    loop_config: Option<ClientLoopConfig>,
    attach_escape: Option<AttachEscapeState>,
    terminal_guard: TerminalGuard,
}

#[cfg(target_os = "minik")]
#[inline(never)]
""" + signature.replace("run_client_with_mode", "prepare_client_minik")
                    .replace("io::Result<()>", "io::Result<Box<ClientStartupMinik>>")
                    + prepare + """    Ok(Box::new(ClientStartupMinik {
        initial, endpoint_catalog: Some(endpoint_catalog),
        geometry: (cols, rows, cell_width_px, cell_height_px, exact_cell_size),
        loop_config: Some(loop_config), attach_escape, terminal_guard,
    }))
}

#[cfg(target_os = "minik")]
#[inline(never)]
fn client_future_minik(
    startup: &mut ClientStartupMinik,
    should_quit: Arc<AtomicBool>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), ClientError>> + '_>> {
    let (cols, rows, width, height, exact) = startup.geometry;
    Box::pin(run_client_loop(
        startup.initial.take(), startup.endpoint_catalog.take().expect("client catalog"),
        cols, rows, width, height, exact, should_quit,
        startup.loop_config.take().expect("client loop configuration"),
        startup.attach_escape.take(), &startup.terminal_guard,
    ))
}

#[cfg(target_os = "minik")]
#[inline(never)]
fn run_prepared_client_minik(mut startup: Box<ClientStartupMinik>) -> io::Result<()> {
""" + run + text[end:])
    edit("app/mod.rs",
         "        event_hub: crate::api::EventHub,\n    ) -> std::io::Result<Self> {",
         '        event_hub: crate::api::EventHub,\n'
         '        #[cfg(target_os = "minik")]\n'
         '        agent_manifest_summaries: Vec<crate::detect::manifest::AgentManifestSummary>,\n'
         '    ) -> std::io::Result<Self> {')
    edit("app/mod.rs",
         "        #[cfg(not(test))]\n        let agent_manifest_summaries",
         '        #[cfg(all(not(test), not(target_os = "minik")))]\n'
         '        let agent_manifest_summaries')
    edit("app/mod.rs",
         "        #[cfg(test)]\n        let agent_manifest_summaries",
         '        #[cfg(all(test, not(target_os = "minik")))]\n'
         '        let agent_manifest_summaries')
    edit("app/mod.rs",
         "Self::try_new(config, policy, config_diagnostic, api_rx, event_hub)",
         'Self::try_new(config, policy, config_diagnostic, api_rx, event_hub,\n'
         '            #[cfg(target_os = "minik")] Vec::new())')
    edit("plugin_installations.rs",
         "                crate::api::EventHub::default(),\n            )",
         '                crate::api::EventHub::default(),\n'
         '                #[cfg(target_os = "minik")] Vec::new(),\n            )', count=2)
    edit("detect/manifest.rs", "Regex::new(pattern)", "compile_manifest_regex(pattern)", count=3)
    edit("detect/manifest.rs", "    manifest: AgentManifest,\n    // Keep Regex search caches",
         '    #[cfg(not(any(target_os = "minik", test)))]\n'
         '    manifest: AgentManifest,\n'
         '    #[cfg(any(target_os = "minik", test))]\n'
         '    manifest: Arc<AgentManifest>,\n    // Keep Regex search caches')
    edit("detect/manifest.rs", "    compiled_rules: Arc<[CompiledRule]>,",
         '    #[cfg(not(any(target_os = "minik", test)))]\n'
         '    compiled_rules: Arc<[CompiledRule]>,\n'
         '    #[cfg(any(target_os = "minik", test))]\n'
         '    compiled_rules: Arc<MinikCompiledRules>,')
    edit("detect/manifest.rs", "    let compiled_rules = compile_manifest(&manifest)?.into();",
         '    #[cfg(not(any(target_os = "minik", test)))]\n'
         '    let compiled_rules = compile_manifest(&manifest)?.into();\n'
         '    #[cfg(any(target_os = "minik", test))]\n'
         '    let (manifest, compiled_rules) = {\n'
         '        // Preserve eager validation, but retain automata only for agents actually inspected.\n'
         '        drop(compile_manifest(&manifest)?);\n'
         '        let manifest = Arc::new(manifest);\n'
         '        let compiled = Arc::new(MinikCompiledRules {\n'
         '            manifest: manifest.clone(), rules: OnceLock::new(),\n'
         '        });\n'
         '        (manifest, compiled)\n'
         '    };')
    edit("detect/manifest.rs", "    let cache = build_manifest_cache();\n",
         '    let cache = build_manifest_cache();\n'
         '    #[cfg(target_os = "minik")]\n'
         '    tracing::debug!("native manifest cache compiled");\n')
    edit("detect/manifest.rs", "    let summaries = manifest_summaries_from_cache(&cache);\n",
         '    let summaries = manifest_summaries_from_cache(&cache);\n'
         '    #[cfg(target_os = "minik")]\n'
         '    tracing::debug!("native manifest summaries cloned");\n')
    file = source / "detect/manifest.rs"
    file.write_text(file.read_text() + r"""

#[cfg(any(target_os = "minik", test))]
#[derive(Debug)]
struct MinikCompiledRules {
    manifest: Arc<AgentManifest>,
    rules: OnceLock<Box<[CompiledRule]>>,
}

#[cfg(any(target_os = "minik", test))]
impl std::ops::Deref for MinikCompiledRules {
    type Target = [CompiledRule];
    fn deref(&self) -> &Self::Target {
        self.rules.get_or_init(|| {
            compile_manifest(&self.manifest)
                .unwrap_or_else(|error| panic!("previously validated manifest {}: {error}", self.manifest.id))
                .into_boxed_slice()
        })
    }
}

fn compile_manifest_regex(pattern: &str) -> Result<Regex, regex::Error> {
    #[cfg(any(target_os = "minik", test))]
    {
        // Bound only the optional lazy-DFA cache; syntax, Unicode and matching stay unchanged.
        #[cfg(target_os = "minik")]
        tracing::debug!(pattern_bytes = pattern.len(), "native manifest regex starting");
        let result = regex::RegexBuilder::new(pattern).dfa_size_limit(32 * 1024).build();
        #[cfg(target_os = "minik")]
        tracing::debug!(succeeded = result.is_ok(), "native manifest regex finished");
        result
    }
    #[cfg(not(any(target_os = "minik", test)))]
    Regex::new(pattern)
}

#[cfg(test)]
mod minik_regex_cache_tests {
    use super::*;

    #[test]
    fn validated_manifests_retain_automata_only_when_inspected() {
        let manifest = bundled_manifest(Agent::Codex).unwrap();
        let loaded = loaded_manifest(manifest, ManifestSource::Bundled, None, None, false).unwrap();
        assert!(loaded.compiled_rules.rules.get().is_none());
        let _summary = manifest_summary_from_loaded(Agent::Codex, loaded.clone());
        assert!(loaded.compiled_rules.rules.get().is_none());
        let expected = compile_manifest(&loaded.manifest).unwrap();
        assert_eq!(loaded.compiled_rules.len(), expected.len());
        assert!(loaded.compiled_rules.rules.get().is_some());
        assert_eq!(loaded.compiled_rules.as_ptr(), loaded.clone().compiled_rules.as_ptr());
        for text in ["", "Waiting for permission", "\u{2801} working",
                     "esc to interrupt", "ordinary shell output"] {
            for (lazy, eager) in loaded.compiled_rules.iter().zip(&expected) {
                assert_eq!(compiled_rule_matches(lazy, text), compiled_rule_matches(eager, text));
            }
        }
    }

    #[test]
    fn bounded_cache_preserves_unicode_captures_and_invalid_patterns() {
        let regex = compile_manifest_regex(r"(?P<word>\p{Greek}+)\s+(?P<count>\d+)").unwrap();
        let captures = regex.captures("\u{3bb} 123").unwrap();
        assert_eq!(&captures["word"], "\u{3bb}");
        assert_eq!(&captures["count"], "123");
        assert!(regex.captures("ascii 123").is_none());
        assert!(compile_manifest_regex("(").is_err());
    }

    #[test]
    fn bounded_cache_matches_default_during_repeated_searches() {
        let pattern = r"[01]*1[01]{14}$";
        let bounded = compile_manifest_regex(pattern).unwrap();
        let default = Regex::new(pattern).unwrap();
        for bits in (0..65_536).step_by(97) {
            let input = format!("{bits:016b}{bits:016b}");
            assert_eq!(bounded.is_match(&input), default.is_match(&input), "{input}");
        }
    }

    #[test]
    fn released_compilation_scratch_preserves_reused_unicode_compiler() {
        use regex_automata::nfa::thompson::{Compiler, pikevm::PikeVM};
        let compiler = Compiler::new();
        for _ in 0..2 {
            for (pattern, text, range) in [
                (r"\p{Greek}+", "!\u{3bb}\u{3b4}!", 1..5),
                (r"\p{Han}+", "!\u{6f22}\u{5b57}!", 1..7),
                (r"\d+", "!\u{661}\u{662}\u{663}!", 1..7),
                (r"(?-u)[A-Z]+", "!ABC!", 1..4),
                (r"a|", "zzz", 0..0),
            ] {
                let nfa = compiler.build(pattern).unwrap();
                let regex = PikeVM::new_from_nfa(nfa).unwrap();
                let mut cache = regex.create_cache();
                assert_eq!(regex.find(&mut cache, text).map(|matched| matched.range()), Some(range));
            }
        }
        let regex = compile_manifest_regex(r"(?P<word>\w+)\s+(?P<count>\d+)").unwrap();
        let captures = regex.captures("\u{6f22}\u{5b57} \u{661}\u{662}\u{663}").unwrap();
        assert_eq!(&captures["word"], "\u{6f22}\u{5b57}");
        assert_eq!(&captures["count"], "\u{661}\u{662}\u{663}");
    }

    #[test]
    fn nfa_defaults_preserve_explicit_acceleration_and_search_results() {
        use regex_automata::meta::Regex as MetaRegex;
        assert!(!MetaRegex::config().get_hybrid());
        assert!(!MetaRegex::config().get_dfa());
        let accelerated = MetaRegex::config().hybrid(true).dfa(true);
        assert!(accelerated.get_hybrid() && accelerated.get_dfa());
        for pattern in [
            r"(?P<word>\p{Greek}+)\s+(?P<count>\d+)",
            r"(?m)^\s*\S+.*(?:waiting|working)\s*$",
            r"[01]*1[01]{14}$",
            r"\b\w+\b",
            r"a|",
        ] {
            let bounded = MetaRegex::new(pattern).unwrap();
            let fast = MetaRegex::builder().configure(accelerated.clone()).build(pattern).unwrap();
            for text in ["", "!\u{3bb}\u{3b4} \u{661}\u{662}!", "a working\nb waiting",
                         "1110001000100010", "\u{6f22}\u{5b57}", "zzz"] {
                let mut expected = fast.create_captures();
                let mut actual = bounded.create_captures();
                fast.captures(text, &mut expected);
                bounded.captures(text, &mut actual);
                assert_eq!(actual.get_match(), expected.get_match(), "{pattern}: {text}");
                for group in 0..actual.group_len() {
                    assert_eq!(actual.get_group(group), expected.get_group(group), "{pattern}: {text}");
                }
            }
        }
    }
}
""")
    edit("config.rs", "mod model;",
         'mod model;\n#[cfg(target_os = "minik")]\npub(crate) use self::model::LoadedConfig;')
    for path, signature in (
        ("persist/io.rs", "pub fn load("),
        ("persist/io.rs", "pub fn load_history("),
        ("product_announcements.rs", "pub fn load_unseen_for_current_version("),
    ):
        edit(path, signature, '#[cfg_attr(target_os = "minik", inline(never))]\n' + signature)
    for indent in ("        ", "    "):
        old = (indent + "let loaded_config = config::Config::load();\n"
               + indent + "exit_if_nested_disabled(&loaded_config.config);")
        new = (indent + '#[cfg(not(target_os = "minik"))]\n'
               + indent + "let loaded_config = config::Config::load();\n"
               + indent + '#[cfg(not(target_os = "minik"))]\n'
               + indent + "exit_if_nested_disabled(&loaded_config.config);\n"
               + indent + '#[cfg(target_os = "minik")]\n'
               + indent + "check_nested_configuration_minik();")
        edit("main.rs", old, new)
    file = source / "main.rs"
    file.write_text('#![cfg_attr(target_os = "minik", feature(minik_process, alloc_error_hook))]\n'
                    '#![cfg_attr(target_os = "minik", no_main)]\n' + file.read_text() + """
#[cfg(target_os = "minik")]
#[inline(never)]
fn check_nested_configuration_minik() {
    let loaded_config = config::Config::load();
    exit_if_nested_disabled(&loaded_config.config);
}

#[cfg(target_os = "minik")]
#[no_mangle]
pub extern "C" fn _start() -> ! {
    std::alloc::set_alloc_error_hook(|layout| {
        unsafe extern "C" {
            fn minik_alloc_report_failure(size: usize, alignment: usize) -> !;
        }
        unsafe {
            minik_alloc_report_failure(layout.size(), layout.align());
        }
    });
    match platform::initialize_terminal().and_then(|()| main()) {
        Ok(()) => std::process::exit(0),
        Err(error) => {
            eprintln!("herdr: {error}");
            std::process::exit(1)
        }
    }
}
""")
    shutil.copyfile(root / "ports/herdr-native/tui_platform.rs", source / "platform/minik.rs")
    file = source / "platform/mod.rs"
    text = file.read_text()
    seam = "        direct_terminal_attach: cfg!(unix),"
    if text.count(seam) != 1:
        raise ValueError("TUI native terminal capability seam changed")
    text = text.replace(seam, '        direct_terminal_attach: cfg!(any(unix, target_os = "minik")),')
    for name in ("spawn_server_signal_monitor", "ignore_server_hangup", "local_stream_peer_description"):
        seam = f"#[cfg(not(unix))]\npub(crate) fn {name}"
        if text.count(seam) != 1:
            raise ValueError(f"TUI native signal seam changed: {name}")
        text = text.replace(seam, f'#[cfg(not(any(unix, target_os = "minik")))]\npub(crate) fn {name}')
    start, end = text.index("pub(crate) enum ServerQuitSignal"), text.index("pub enum Signal")
    segment = text[start:end].replace("#[cfg(unix)]", '#[cfg(any(unix, target_os = "minik"))]') \
        .replace("#[cfg(not(unix))]", '#[cfg(not(any(unix, target_os = "minik")))]')
    text = text[:start] + segment + text[end:]
    file.write_text(text + '\n#[cfg(target_os = "minik")]\nmod minik;\n'
                    '#[cfg(target_os = "minik")]\npub(crate) use minik::*;\n'
                    '#[cfg(target_os = "minik")]\nmod minik_process;\n'
                    '#[cfg(target_os = "minik")]\npub(crate) use minik_process::*;\n')
    shutil.copyfile(root / "ports/herdr-native/tui_process.rs", source / "platform/minik_process.rs")
    edit("platform/mod.rs", "pub(crate) fn server_hangup_is_recent() -> bool {",
         'pub(crate) fn server_hangup_is_recent() -> bool {\n'
         '    #[cfg(target_os = "minik")]\n    return minik::recent_server_hangup();')
    file = source / "server/headless.rs"
    text = file.read_text()
    for name in ("client_listener", "next_client_id"):
        text = text.replace(f"    #[cfg(unix)]\n    {name}", f'    #[cfg(any(unix, target_os = "minik"))]\n    {name}')
        text = text.replace(f"            #[cfg(unix)]\n            {name}", f'            #[cfg(any(unix, target_os = "minik"))]\n            {name}')
    text = text.replace("#[cfg(unix)]\nuse interprocess::local_socket::ListenerNonblockingMode;",
                        '#[cfg(any(unix, target_os = "minik"))]\nuse interprocess::local_socket::ListenerNonblockingMode;')
    text = text.replace("        #[cfg(unix)]\n        listener.set_nonblocking", '        #[cfg(any(unix, target_os = "minik"))]\n        listener.set_nonblocking')
    text = text.replace("    #[cfg(unix)]\n    fn accept_client_connections", '    #[cfg(any(unix, target_os = "minik"))]\n    fn accept_client_connections')
    text = text.replace("            #[cfg(unix)]\n            self.accept_client_connections", '            #[cfg(any(unix, target_os = "minik"))]\n            self.accept_client_connections')
    text = text.replace("#[cfg(unix)]\nuse crate::server::client_transport", '#[cfg(any(unix, target_os = "minik"))]\nuse crate::server::client_transport')
    text = text.replace("#[cfg(unix)]\nuse crate::server::client_accept", '#[cfg(any(unix, target_os = "minik"))]\nuse crate::server::client_accept')
    file.write_text(text)
    edit("server/mod.rs", "#[cfg(unix)]\npub(crate) mod client_accept;",
         '#[cfg(any(unix, target_os = "minik"))]\npub(crate) mod client_accept;')
    file = source / "ipc.rs"
    text = file.read_text()
    # Only select OS-independent filesystem-name/read paths, not Unix metadata or libc.
    for seam in ("type PrivateLocalListener = LocalListener;",
                 "use interprocess::local_socket::traits::Stream as _;",
                 "fn probe_stream_closed(stream: &mut LocalStream)"):
        text = text.replace("#[cfg(unix)]\n" + seam, '#[cfg(any(unix, target_os = "minik"))]\n' + seam)
    for start, end in (("pub(crate) fn connect_local_stream(", "pub(crate) fn connect_local_stream_cancellable("),
                       ("pub(crate) fn connect_local_stream_cancellable(", "pub(crate) fn prepare_socket_path("),
                       ("pub(crate) fn set_local_stream_polling(", "pub(crate) fn poll_local_stream_read("),
                       ("pub(crate) fn poll_local_stream_read_count(", "fn probe_stream_closed(")):
        a, b = text.index(start), text.index(end)
        text = text[:a] + text[a:b].replace("#[cfg(unix)]", '#[cfg(any(unix, target_os = "minik"))]') + text[b:]
    text = text.replace("#[derive(Clone, Debug, Eq, PartialEq)]", """#[derive(Clone, Debug)]
#[cfg_attr(not(target_os = "minik"), derive(Eq, PartialEq))]""", 1)
    text = text.replace("pub(crate) struct SocketFileIdentity {", """pub(crate) struct SocketFileIdentity {
    #[cfg(target_os = "minik")]
    retained: std::sync::Arc<std::fs::File>,
    #[cfg(target_os = "minik")]
    node: u64,""", 1)
    text = text.replace("pub(crate) fn socket_file_identity(path: &Path) -> io::Result<SocketFileIdentity> {",
                        """pub(crate) fn socket_file_identity(path: &Path) -> io::Result<SocketFileIdentity> {
    #[cfg(target_os = "minik")]
    {
        let (retained, node) = crate::platform::socket_identity(path)?;
        Ok(SocketFileIdentity { retained, node })
    }""", 1)
    file.write_text(text + """
#[cfg(target_os = "minik")]
impl PartialEq for SocketFileIdentity {
    fn eq(&self, other: &Self) -> bool {
        let _retain = (&self.retained, &other.retained);
        self.node == other.node
    }
}
#[cfg(target_os = "minik")]
impl Eq for SocketFileIdentity {}
#[cfg(target_os = "minik")]
pub(crate) use crate::platform::restrict_socket_permissions;
""")
    edit("integration/config_file.rs",
         "    if metadata.is_file() && crate::platform::config_file_link_count(path)? > 1 {",
         """    #[cfg(target_os = "minik")]
    if metadata.is_file() {
        // Native Minik has neither hardlinks nor symlinks; retain and validate the actual node.
        return crate::platform::check_config_write_target(path);
    }
    #[cfg(not(target_os = "minik"))]
    if metadata.is_file() && crate::platform::config_file_link_count(path)? > 1 {""")
    file = source / "remote/attach.rs"
    file.write_text(file.read_text() + '\n#[cfg(target_os = "minik")]\nuse interprocess::local_socket::traits::Listener as _;\n')
    file = source / "server/clipboard_image.rs"
    text = file.read_text().replace("        restrict_file_options(&mut options);",
                                   '        #[cfg(not(target_os = "minik"))]\n        restrict_file_options(&mut options);')
    text = text.replace("        let mut file = match options.open(&path) {",
                        '        #[cfg(not(target_os = "minik"))]\n        let opened = options.open(&path);\n'
                        '        #[cfg(target_os = "minik")]\n        let opened = crate::minik::files::private_file(&path);\n'
                        '        let mut file = match opened {')
    text = text.replace("fn staging_dir() -> PathBuf {", """fn staging_dir() -> PathBuf {
    #[cfg(target_os = "minik")]
    let user_id = crate::minik::files::user_id().expect("native clipboard user identity unavailable");""")
    file.write_text(text + """
#[cfg(target_os = "minik")]
fn restrict_dir_permissions(dir: &Path) -> io::Result<()> {
    crate::minik::files::tighten_private_dir(dir)
}
""")
