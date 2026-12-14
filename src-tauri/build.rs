const APP_COMMANDS: &[&str] = &[
    "change_binding",
    "reset_binding",
    "get_shortcut_registration_errors",
    "get_key_labels",
    "get_recorded_key_names",
    "change_audio_feedback_setting",
    "change_audio_feedback_volume_setting",
    "change_sound_theme_setting",
    "change_theme_setting",
    "change_accent_color_setting",
    "change_start_hidden_setting",
    "change_autostart_setting",
    "change_selected_language_setting",
    "change_overlay_position_setting",
    "change_overlay_style_setting",
    "change_debug_mode_setting",
    "change_word_correction_threshold_setting",
    "change_extra_recording_buffer_setting",
    "change_paste_delay_ms_setting",
    "change_paste_delay_after_ms_setting",
    "change_reliable_paste_setting",
    "change_paste_method_setting",
    "change_clipboard_handling_setting",
    "change_auto_submit_setting",
    "change_auto_submit_key_setting",
    "change_experimental_enabled_setting",
    "update_custom_words",
    "change_learn_words_mode_setting",
    "export_custom_words",
    "preview_custom_words_import",
    "suspend_all_bindings",
    "resume_all_bindings",
    "change_mute_while_recording_setting",
    "change_media_during_dictation_setting",
    "change_leading_space_setting",
    "change_append_trailing_space_setting",
    "change_lazy_stream_close_setting",
    "change_ai_cleanup_setting",
    "change_dictation_style_setting",
    "change_category_styles_setting",
    "change_category_languages_setting",
    "change_window_names_setting",
    "change_whisper_mode_setting",
    "change_cleanup_short_dictations_setting",
    "change_app_language_setting",
    "change_update_checks_setting",
    "change_show_whats_new_on_update_setting",
    "change_whats_new_last_seen_version_setting",
    "change_show_tray_icon_setting",
    "show_main_window_command",
    "report_settings_view",
    "report_opened_meeting",
    "get_last_settings_section",
    "hold_settings_window",
    "release_settings_window",
    "take_main_action",
    "take_meetings_action",
    "relaunch_after_update",
    "prepare_update_install",
    "get_update_status",
    "check_for_updates",
    "cancel_operation",
    "copy_notice_again",
    "copy_meeting_notice",
    "open_meeting_notice",
    "accept_word_suggestion",
    "dismiss_word_suggestion",
    "fit_copy_notice",
    "restore_cancelled_dictation",
    "get_app_dir_path",
    "get_app_settings",
    "get_default_settings",
    "get_log_dir_path",
    "set_log_level",
    "open_recordings_folder",
    "open_log_dir",
    "open_app_data_dir",
    "repair_accessibility_permission",
    "open_microphone_settings",
    "get_microphone_authorization_status",
    "initialize_enigo",
    "initialize_shortcuts",
    "update_microphone_mode",
    "get_available_microphones",
    "set_selected_microphone",
    "set_prefer_builtin_microphone",
    "get_available_output_devices",
    "set_selected_output_device",
    "play_test_sound",
    "check_custom_sounds",
    "set_clamshell_microphone",
    "get_microphone_channels",
    "set_selected_channel",
    "get_codex_auth_status",
    "sign_in_with_chatgpt",
    "cancel_chatgpt_sign_in",
    "sign_out_of_chatgpt",
    "complete_onboarding",
    "change_transcription_engine_setting",
    "switch_to_local_when_ready",
    "change_local_stt_card_dismissed_setting",
    "change_cloud_stream_enabled_setting",
    "change_dictation_live_text_setting",
    "change_voice_commands_enabled_setting",
    "finish_history_pick",
    "get_history_entries",
    "search_history",
    "get_insights",
    "copy_insights_card",
    "save_insights_card",
    "toggle_history_entry_saved",
    "get_audio_file_path",
    "delete_history_entry",
    "clear_history",
    "retry_history_entry_transcription",
    "get_retranscribe_languages",
    "get_history_versions",
    "restore_history_version",
    "update_history_limit",
    "update_recording_retention_period",
    "is_laptop",
    "get_meeting_runtime",
    "start_meeting",
    "stop_meeting",
    "discard_meeting",
    "get_meetings",
    "search_meetings",
    "delete_meeting",
    "get_meeting",
    "rename_meeting",
    "rename_speaker",
    "retry_meeting",
    "reanalyze_meeting",
    "import_meeting_audio",
    "cancel_meeting_import",
    "get_meeting_import",
    "retry_meeting_summary",
    "delete_meeting_audio",
    "retranscribe_meeting",
    "get_local_model_status",
    "download_local_model",
    "cancel_local_model_download",
    "delete_local_model",
    "copy_meeting_markdown",
    "export_meeting_markdown",
    "export_meeting_transcript",
    "get_meeting_capabilities",
    "get_system_audio_permission",
    "open_system_audio_privacy_settings",
    "change_meetings_enabled_setting",
    "change_meeting_capture_mode_setting",
    "change_meeting_call_audio_only_setting",
    "change_meeting_audio_retention_setting",
    "get_meetings_storage",
    "change_meeting_call_prompt_setting",
    "meeting_calendar_access",
    "change_meeting_calendar_setting",
    "open_calendar_privacy_settings",
    "change_mcp_enabled_setting",
    "change_mcp_include_dictations_setting",
    "get_mcp_setup",
    "answer_call_prompt",
    "fit_call_prompt",
    "get_call_prompt",
    "change_meeting_live_transcript_setting",
    "change_meeting_alert_words_setting",
    "set_meeting_sound_muted",
    "change_meeting_on_device_setting",
    "get_live_transcript",
];

fn main() {
    generate_tray_translations();
    build_swift_bridges();
    build_meetings_helper();
    stage_transcribe_libs();
    // After stage_transcribe_libs, which empties transcribe-libs/.
    stage_vc_runtime();
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(APP_COMMANDS));
    let attributes = embed_windows_manifest(attributes);
    tauri_build::try_build(attributes).expect("failed to build Tauri application ACL");
}

/// Tauri puts its Windows manifest (Common Controls 6, which WebView2 and
/// tauri need) in a resource linked into the app binary only, so the test
/// binaries fail to start with STATUS_ENTRYPOINT_NOT_FOUND. The linker
/// embeds the same manifest into every binary instead.
fn embed_windows_manifest(attributes: tauri_build::Attributes) -> tauri_build::Attributes {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return attributes;
    }
    let manifest = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("windows-app-manifest.xml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    attributes.windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest())
}

/// Copies transcribe.cpp's DLLs, and the CPU modules it picks from for the
/// user's processor, into `transcribe-libs/`, which the Windows installer
/// ships beside the app (`tauri.windows.conf.json`). Builds that link it
/// statically, every Mac, advertise no runtime directory.
fn stage_transcribe_libs() {
    use std::path::{Path, PathBuf};

    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_RUNTIME_DIR");
    println!("cargo:rerun-if-env-changed=DEP_TRANSCRIBE_CPP_MODULE_DIR");
    let Some(runtime_dir) = std::env::var_os("DEP_TRANSCRIBE_CPP_RUNTIME_DIR") else {
        return;
    };
    let dest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("transcribe-libs");
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).expect("transcribe-libs/ is writable");
    let copy_dlls = |source: &Path| -> usize {
        std::fs::read_dir(source)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", source.display()))
            .map(|entry| entry.expect("the directory entry is readable").path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "dll"))
            .map(|path| {
                std::fs::copy(&path, dest.join(path.file_name().unwrap()))
                    .expect("the DLL can be copied");
            })
            .count()
    };
    // An installer without them would ship an app that cannot start.
    let runtime_dir = PathBuf::from(runtime_dir);
    assert!(
        copy_dlls(&runtime_dir) > 0,
        "no DLLs in {}",
        runtime_dir.display()
    );
    if let Some(module_dir) = std::env::var_os("DEP_TRANSCRIBE_CPP_MODULE_DIR") {
        let module_dir = PathBuf::from(module_dir);
        assert!(
            copy_dlls(&module_dir) > 0,
            "no backend modules in {}",
            module_dir.display()
        );
    }
}

/// Copies the Visual C++ runtime DLLs into `transcribe-libs/`, so Murmur
/// starts on a PC without the Visual C++ Redistributable. The
/// app and transcribe.cpp link it dynamically, and Windows loads a DLL from
/// the app's folder first. `MURMUR_VC_REDIST_DIRS` names the redist folders
/// of the Visual Studio that compiled them (`.github/scripts/windows-vc-runtime.ps1`);
/// without it, as in a local build, nothing is copied.
fn stage_vc_runtime() {
    use std::path::PathBuf;

    println!("cargo:rerun-if-env-changed=MURMUR_VC_REDIST_DIRS");
    let Some(redist_dirs) = std::env::var_os("MURMUR_VC_REDIST_DIRS") else {
        return;
    };
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("transcribe-libs");
    std::fs::create_dir_all(&dest).expect("transcribe-libs/ is writable");
    let mut copied = Vec::new();
    for dir in std::env::split_paths(&redist_dirs) {
        for path in std::fs::read_dir(&dir)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", dir.display()))
            .map(|entry| entry.expect("the directory entry is readable").path())
        {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let runtime = ["msvcp140", "vcruntime140", "vcomp140"]
                .iter()
                .any(|family| name.starts_with(family));
            if runtime && name.ends_with(".dll") {
                std::fs::copy(&path, dest.join(&name)).expect("the DLL can be copied");
                copied.push(name);
            }
        }
    }
    // An installer without them would ship an app that cannot start on a PC
    // without the redistributable.
    for required in ["msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll"] {
        assert!(
            copied.iter().any(|name| name == required),
            "no {required} in MURMUR_VC_REDIST_DIRS"
        );
    }
}

fn generate_tray_translations() {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR is set by Cargo");
    let locales_dir = Path::new("../src/i18n/locales");
    println!("cargo:rerun-if-changed=../src/i18n/locales");

    let mut translations: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    let mut key_names: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for entry_result in fs::read_dir(locales_dir).expect("locale directory is readable") {
        let entry = entry_result.expect("locale directory entry is readable");
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(language) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let json_path = path.join("translation.json");
        println!("cargo:rerun-if-changed={}", json_path.display());
        let content = fs::read_to_string(&json_path).expect("locale file is readable");
        let parsed: serde_json::Value =
            serde_json::from_str(&content).expect("locale file contains valid JSON");
        if let Some(mut tray) = parsed.get("tray").cloned() {
            // The overlay formats the date with the list's template, not a
            // second translation that could give the meeting another name.
            tray.as_object_mut()
                .expect("tray translations are an object")
                .insert(
                    "overlayMeetingUntitled".to_string(),
                    parsed["meetings"]["list"]["untitled"].clone(),
                );
            translations.insert(language.to_string(), tray);
        }
        if let Some(names) = parsed
            .get("keyNames")
            .and_then(serde_json::Value::as_object)
        {
            let entries = names
                .iter()
                .map(|(key, value)| {
                    let label = value
                        .as_str()
                        .unwrap_or_else(|| panic!("{language} keyNames.{key} must be a string"));
                    (key.clone(), label.to_string())
                })
                .collect();
            key_names.insert(language.to_string(), entries);
        }
    }

    let english = translations
        .get("en")
        .and_then(serde_json::Value::as_object)
        .expect("English tray translations define the schema");
    let fields = english
        .keys()
        .map(|key| (camel_to_snake(key), key.clone()))
        .collect::<Vec<_>>();
    // Strings only macOS code reads: on Windows they would be dead fields.
    const MACOS_ONLY: &[&str] = &[
        "muteMeetingSound",
        "unmuteMeetingSound",
        "overlayWordHeard",
        "overlayUnmute",
    ];
    for key in MACOS_ONLY {
        assert!(
            english.contains_key(*key),
            "macOS-only tray key {key} is not in the English tray translations"
        );
    }
    let cfg_for = |json_key: &str| {
        if MACOS_ONLY.contains(&json_key) {
            "#[cfg(target_os = \"macos\")] "
        } else {
            ""
        }
    };

    let mut output = String::from("// Auto-generated from locale files. Do not edit.\n\n");
    output.push_str("#[derive(Debug, Clone)]\npub struct TrayStrings {\n");
    output.push_str("    pub locale: &'static str,\n");
    for (field, json_key) in &fields {
        let cfg = cfg_for(json_key);
        output.push_str(&format!("    {cfg}pub {field}: String,\n"));
    }
    output.push_str("}\n\n");
    output.push_str("impl TrayStrings {\n");
    output.push_str("    pub fn key_name(&self, key: &str) -> Option<&'static str> {\n");
    output.push_str("        match (self.locale, key) {\n");
    for (language, names) in &key_names {
        for (key, label) in names {
            output.push_str(&format!(
                "            (\"{}\", \"{}\") => Some(\"{}\"),\n",
                escape_string(language),
                escape_string(key),
                escape_string(label),
            ));
        }
    }
    output.push_str("            _ => None,\n");
    output.push_str("        }\n");
    output.push_str("    }\n");
    output.push_str("}\n\n");
    output.push_str(
        "pub static TRANSLATIONS: Lazy<HashMap<&'static str, TrayStrings>> = Lazy::new(|| {\n    let mut map = HashMap::new();\n",
    );
    for (language, tray) in &translations {
        output.push_str(&format!("    map.insert(\"{language}\", TrayStrings {{\n"));
        output.push_str(&format!("        locale: \"{language}\",\n"));
        for (field, json_key) in &fields {
            let value = tray
                .get(json_key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or_else(|| panic!("{language} tray.{json_key} must be a string"));
            output.push_str(&format!(
                "        {}{field}: \"{}\".to_string(),\n",
                cfg_for(json_key),
                escape_string(value)
            ));
        }
        output.push_str("    });\n");
    }
    output.push_str("    map\n});\n");

    fs::write(Path::new(&out_dir).join("tray_translations.rs"), output)
        .expect("generated tray translations are writable");
}

/// Compiles each Swift bridge in `swift/` into a static library: the meeting
/// system-audio tap and the meeting audio compression, and EventKit. The tap needs Apple
/// silicon, so Intel builds get Rust's stubs for it; compression only needs
/// AudioToolbox, which Intel Macs have too.
fn build_swift_bridges() {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    // The tap comes first: Intel builds skip it.
    const BRIDGES: [(&str, &str, &str); 3] = [
        (
            "swift/meeting_audio.swift",
            "MurmurMeetingAudio",
            "murmur_meeting_audio",
        ),
        (
            "swift/meeting_archive.swift",
            "MurmurMeetingArchive",
            "murmur_meeting_archive",
        ),
        (
            "swift/meeting_calendar.swift",
            "MurmurCalendar",
            "murmur_calendar",
        ),
    ];
    for (source, _, _) in BRIDGES {
        println!("cargo:rerun-if-changed={source}");
    }
    println!("cargo:rerun-if-env-changed=SDKROOT");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let (bridges, swift_target) = match (target_os.as_str(), target_arch.as_str()) {
        ("macos", "aarch64") => (&BRIDGES[..], "arm64-apple-macosx11.0"),
        ("macos", "x86_64") => (&BRIDGES[1..], "x86_64-apple-macosx11.0"),
        _ => return,
    };

    let xcrun = |args: &[&str]| -> String {
        let output = Command::new("xcrun")
            .args(args)
            .output()
            .expect("xcrun runs");
        assert!(output.status.success(), "xcrun {args:?} failed");
        String::from_utf8(output.stdout)
            .expect("xcrun prints UTF-8")
            .trim()
            .to_string()
    };
    let sdk = std::env::var("SDKROOT")
        .ok()
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| xcrun(&["--sdk", "macosx", "--show-sdk-path"]));
    let swiftc = xcrun(&["--sdk", "macosx", "--find", "swiftc"]);
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by Cargo"));

    for &(source, module, library) in bridges {
        let object = out_dir.join(format!("{library}.o"));
        let status = Command::new(&swiftc)
            .args(["-parse-as-library", "-swift-version", "5", "-O", "-c"])
            .args(["-target", swift_target, "-sdk", &sdk])
            // The bridges use no Swift concurrency, but Foundation's import
            // still asks to link it. Below macOS 12 that is
            // `@rpath/libswift_Concurrency.dylib`, which the bundle does not
            // ship.
            .args([
                "-Xfrontend",
                "-disable-autolink-library",
                "-Xfrontend",
                "swift_Concurrency",
                "-Xfrontend",
                "-disable-autolinking-runtime-compatibility-concurrency",
            ])
            .arg("-module-name")
            .arg(module)
            .arg(source)
            .arg("-o")
            .arg(&object)
            .status()
            .expect("swiftc runs");
        assert!(status.success(), "swiftc failed to compile {source}");
        let status = Command::new("libtool")
            .args(["-static", "-o"])
            .arg(out_dir.join(format!("lib{library}.a")))
            .arg(&object)
            .status()
            .expect("libtool runs");
        assert!(
            status.success(),
            "libtool failed to archive the Swift bridge {source}"
        );
        println!("cargo:rustc-link-lib=static={library}");
    }

    let toolchain_swift = Path::new(&swiftc)
        .parent()
        .and_then(Path::parent)
        .expect("swiftc sits in <toolchain>/usr/bin")
        .join("lib/swift/macosx");
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!(
        "cargo:rustc-link-search=native={}",
        toolchain_swift.display()
    );
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=EventKit");
    println!("cargo:rustc-link-lib=framework=CoreAudio");
    println!("cargo:rustc-link-lib=framework=AudioToolbox");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

/// Builds `murmur-meetings-helper`, the on-device meeting analysis (FluidAudio,
/// macOS 14, Apple silicon), where Tauri bundles it from: `binaries/` with the
/// target triple. Intel builds get a stub that reports the analysis as
/// unsupported, so meetings fall back to one speaker per track.
fn build_meetings_helper() {
    use std::path::Path;
    use std::process::Command;

    const PACKAGE: &str = "swift/MurmurMeetingsHelper";
    for path in ["Package.swift", "Package.resolved", "Sources"] {
        println!("cargo:rerun-if-changed={PACKAGE}/{path}");
    }
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "macos" {
        return;
    }
    let target = std::env::var("TARGET").expect("TARGET is set by Cargo");
    std::fs::create_dir_all("binaries").expect("binaries/ is writable");
    let destination = Path::new("binaries").join(format!("murmur-meetings-helper-{target}"));
    println!("cargo:rerun-if-changed={}", destination.display());

    if target == "aarch64-apple-darwin" {
        let swift_build = |extra: &[&str]| {
            Command::new("swift")
                .args([
                    "build",
                    "-c",
                    "release",
                    "--arch",
                    "arm64",
                    "--package-path",
                ])
                .arg(PACKAGE)
                .args(extra)
                .output()
                .expect("swift runs (Xcode 26 or later, with Swift 6.2, is needed for the meetings helper)")
        };
        let built = swift_build(&[]);
        assert!(
            built.status.success(),
            "swift build failed for {PACKAGE}:\n{}{}",
            String::from_utf8_lossy(&built.stdout),
            String::from_utf8_lossy(&built.stderr)
        );
        // Where the products go depends on the toolchain.
        let bin = swift_build(&["--show-bin-path"]);
        assert!(bin.status.success(), "swift cannot tell its build folder");
        let bin = String::from_utf8(bin.stdout).expect("swift prints UTF-8");
        std::fs::copy(
            Path::new(bin.trim()).join("murmur-meetings-helper"),
            &destination,
        )
        .expect("the built helper can be copied");
        return;
    }

    let out_dir = std::env::var("OUT_DIR").expect("OUT_DIR is set by Cargo");
    let source = Path::new(&out_dir).join("meetings_helper_stub.c");
    std::fs::write(
        &source,
        "#include <stdio.h>\nint main(void) {\n  puts(\"{\\\"type\\\":\\\"error\\\",\\\"stage\\\":\\\"analyze\\\",\\\"code\\\":\\\"unsupported\\\",\\\"message\\\":\\\"needs Apple silicon\\\"}\");\n  puts(\"{\\\"type\\\":\\\"done\\\"}\");\n  return 0;\n}\n",
    )
    .expect("the helper stub source is writable");
    let arch = target.split('-').next().unwrap_or("x86_64");
    let status = Command::new("cc")
        .args(["-arch", arch, "-mmacosx-version-min=10.15", "-O2", "-o"])
        .arg(&destination)
        .arg(&source)
        .status()
        .expect("cc runs");
    assert!(
        status.success(),
        "cc failed to build the meetings helper stub"
    );
}

fn camel_to_snake(value: &str) -> String {
    value
        .chars()
        .enumerate()
        .fold(String::new(), |mut output, (index, character)| {
            if character.is_uppercase() && index > 0 {
                output.push('_');
            }
            output.extend(character.to_lowercase());
            output
        })
}

fn escape_string(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}
