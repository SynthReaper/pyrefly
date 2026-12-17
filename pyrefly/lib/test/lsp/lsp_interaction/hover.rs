/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use std::fs;
use std::sync::Arc;

use crossbeam_channel::Receiver;
use lsp_types::Uri;
use pyrefly_lsp_test::object_model::InitializeSettings;
use pyrefly_lsp_test::object_model::LspInteraction;
use pyrefly_lsp_test::object_model::LspInteractionArgs;
use pyrefly_lsp_test::object_model::RecordedTelemetryEvent;
use pyrefly_lsp_test::object_model::TestTelemetry;
use serde_json::json;
use tempfile::TempDir;

use crate::test::lsp::lsp_interaction::util::ide_types_for_replaced_imports;
use crate::test::lsp::lsp_interaction::util::wait_for_disk_invalidation;
use crate::test::lsp::lsp_interaction::util::wait_for_watcher_invalidation;
use crate::test::util::get_test_files_root;

#[test]
fn hover_dunder_all_unimported_submodule_has_fallback() {
    let root = TempDir::new().unwrap();
    fs::create_dir(root.path().join("pkg")).unwrap();
    fs::write(
        root.path().join("pkg").join("__init__.py"),
        "__all__ = ['sub']\n",
    )
    .unwrap();
    fs::write(root.path().join("pkg").join("sub.py"), "value = 1\n").unwrap();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction.initialize(Default::default()).unwrap();
    interaction.client.did_open("pkg/__init__.py");
    interaction
        .client
        .hover("pkg/__init__.py", 0, 13)
        .expect_hover_response_with_markup(|value| value.is_some_and(|text| text.contains("sub")))
        .unwrap();
    interaction.shutdown().unwrap();
}

#[test]
fn hover_dunder_all_uses_open_buffer_export() {
    let root = TempDir::new().unwrap();
    fs::write(root.path().join("main.pyi"), "value: bytes\n").unwrap();
    fs::write(
        root.path().join("main.py"),
        "value = 1\n__all__ = ['value']\n",
    )
    .unwrap();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction.initialize(Default::default()).unwrap();
    interaction.client.did_open("main.py");
    interaction.client.did_change(
        "main.py",
        "\nvalue = 1\nvalue = 'final'\n__all__ = ['value']\n",
    );
    interaction
        .client
        .hover("main.py", 3, 13)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| text.contains("(variable) value: str"))
        })
        .unwrap();
    interaction.shutdown().unwrap();
}

#[test]
fn hover_dunder_all_uses_unopened_dependency_export() {
    for with_stub in [false, true] {
        let root = TempDir::new().unwrap();
        fs::write(root.path().join("dep.py"), "value: int = 1\n").unwrap();
        if with_stub {
            fs::write(root.path().join("dep.pyi"), "value: str\n").unwrap();
        }
        fs::write(
            root.path().join("main.py"),
            "from dep import value as public\n__all__ = ['public']\n",
        )
        .unwrap();
        let mut interaction = LspInteraction::new();
        interaction.set_root(root.path().to_path_buf());
        interaction.initialize(Default::default()).unwrap();
        interaction.client.did_open("main.py");
        let expected = if with_stub {
            "value: str"
        } else {
            "value: int"
        };
        interaction
            .client
            .hover("main.py", 1, 13)
            .expect_hover_response_with_markup(|value| {
                value.is_some_and(|text| text.contains(expected))
            })
            .unwrap();
        interaction.shutdown().unwrap();
    }
}

#[test]
fn test_hover_basic() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().join("basic"));
    interaction
        .initialize(InitializeSettings {
            configuration: Some(None),
            ..Default::default()
        })
        .unwrap();

    interaction.client.did_open("bar.py");

    interaction
        .client
        .hover("bar.py", 7, 5)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "```python\n(variable) foo: Literal[3]\n```",
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn hover_on_attr_of_pyi_assignment_shows_pyi_type() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            ..Default::default()
        })
        .unwrap();
    let file = "attributes_of_py/src_with_assignments.py";
    interaction.client.did_open(file);

    interaction
        .client
        .hover(file, 8, 8)
        .expect_hover_response_with_markup(|x| x.is_some_and(|x| x.contains("y: int")))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn hover_attribute_prefers_py_docstring_over_pyi() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            configuration: Some(None),
            ..Default::default()
        })
        .unwrap();

    let file = "attributes_of_py_docstrings/src.py";
    interaction.client.did_open(file);
    interaction
        .client
        .hover(file, 9, 10)
        .expect_hover_response_with_markup(|x| {
            x.is_some_and(|x| {
                // a link to the .pyi file proves that the type is coming from the .pyi
                x.contains("Docstring coming from the .py implementation.") && x.contains("lib.pyi")
            })
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn hover_shows_third_party_function_name() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().join("rename_third_party"));
    interaction
        .initialize(InitializeSettings {
            configuration: Some(None),
            ..Default::default()
        })
        .unwrap();

    interaction.client.did_open("user_code.py");
    // Column/line values follow LSP's zero-based positions
    interaction
        .client
        .hover("user_code.py", 14, 25)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| text.contains("external_function"))
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_hover_import() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().join("basic"));
    interaction
        .initialize(InitializeSettings {
            configuration: Some(None),
            ..Default::default()
        })
        .unwrap();

    interaction.client.did_open("foo.py");

    interaction
        .client
        .hover("foo.py", 6, 16)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| {
                text.contains("(class) Bar: def Bar() -> Bar: ...")
                    && text.contains(
                        Uri::from_file_path(root.path().join("basic/bar.py"))
                            .unwrap()
                            .as_str(),
                    )
            })
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_hover_suppressed_error() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            configuration: Some(Some(
                json!([{"pyrefly": {"displayTypeErrors": "force-on"}}]),
            )),
            ..Default::default()
        })
        .unwrap();

    interaction.client.did_open("suppression.py");

    // Standalone suppression, next line has a suppressed error
    interaction
        .client
        .hover("suppression.py", 5, 10)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**Suppressed Error**\n\n`unsupported-operation`: `+` is not supported between `Literal[1]` and `Literal['']`\n  Argument `Literal['']` is not assignable to parameter `value` with type `int` in function `int.__add__`",
            }
        })).unwrap();

    // Trailing suppression, same line has a suppressed error
    interaction
        .client
        .hover("suppression.py", 8, 15)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**Suppressed Error**\n\n`unsupported-operation`: `+` is not supported between `Literal[2]` and `Literal['']`\n  Argument `Literal['']` is not assignable to parameter `value` with type `int` in function `int.__add__`",
            }
        })).unwrap();

    // Trailing suppression, suppressed error does not match
    interaction
        .client
        .hover("suppression.py", 10, 15)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**No errors suppressed by this ignore**\n\n_The ignore comment may have an incorrect error code or there may be no errors on this line._",
            }
        })).unwrap();

    // Trailing suppression, next line has an unsuppressed error
    interaction
        .client
        .hover("suppression.py", 12, 15)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**No errors suppressed by this ignore**\n\n_The ignore comment may have an incorrect error code or there may be no errors on this line._",
            }
        })).unwrap();

    // Standalone suppression, no errors
    interaction
        .client
        .hover("suppression.py", 15, 10)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**No errors suppressed by this ignore**\n\n_The ignore comment may have an incorrect error code or there may be no errors on this line._",
            }
        })).unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_hover_suppressed_error_subkind() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            configuration: Some(Some(
                json!([{"pyrefly": {"displayTypeErrors": "force-on"}}]),
            )),
            ..Default::default()
        })
        .unwrap();

    interaction.client.did_open("suppression_subkind.py");

    // bad-override-mutable-attribute is a sub-kind of bad-override, so
    // `# pyrefly: ignore[bad-override]` should suppress it and hovering
    // over the comment should show the suppressed error.
    interaction
        .client
        .hover("suppression_subkind.py", 11, 15)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**Suppressed Error**\n\n`bad-override-mutable-attribute`: Class member `B.x` overrides parent class `A` in an inconsistent manner\n  `B.x` has type `int`, which is not consistent with `int | str` in `A.x` (the type of read-write attributes cannot be changed)",
            }
        })).unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_hover_suppressed_error_deprecated_alias() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            configuration: Some(Some(
                json!([{"pyrefly": {"displayTypeErrors": "force-on"}}]),
            )),
            ..Default::default()
        })
        .unwrap();

    interaction
        .client
        .did_open("suppression_deprecated_alias.py");

    // bad-override-param-name error suppressed via the deprecated alias
    // bad-param-name-override. Hovering should show the suppressed error
    // with the new error code name.
    interaction
        .client
        .hover("suppression_deprecated_alias.py", 12, 40)
        .expect_response(json!({
            "contents": {
                "kind": "markdown",
                "value": "**Suppressed Error**\n\n`bad-override-param-name`: Class member `B.f` overrides parent class `A` in an inconsistent manner\n  Got parameter name `x1`, expected `x`",
            }
        })).unwrap();

    interaction.shutdown().unwrap();
}

/// The note that hover adds at the end of the first line when type checking sees `Any` but the
/// hover shows a real type.
const CHECKED_AS_ANY: &str = "# checked as Any";

#[test]
fn hover_for_import_replaced_with_any_is_unknown_by_default() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().join("replace_imports_with_any_definition"));
    interaction
        .initialize(InitializeSettings::default())
        .unwrap();
    interaction.client.did_open("main.py");

    interaction
        .client
        .hover("main.py", 7, 9)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| text.contains("(variable) Target: Unknown"))
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn hover_for_import_replaced_with_any_shows_source_type() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().join("replace_imports_with_any_definition"));
    interaction
        .initialize(ide_types_for_replaced_imports())
        .unwrap();
    interaction.client.did_open("main.py");

    interaction
        .client
        .hover("main.py", 7, 9)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| {
                text.contains("(class) Target: def Target(self: Target) -> Target")
                    && text.contains(CHECKED_AS_ANY)
            })
        })
        .unwrap();

    interaction.client.did_open("module_boundary.py");
    interaction
        .client
        .hover("module_boundary.py", 7, 18)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| text.contains("Target") && !text.contains("Unknown"))
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn hover_and_signature_help_for_transitive_replace_imports_with_any() {
    let root = TempDir::new().unwrap();
    fs::create_dir_all(root.path().join("site_packages/tablelib/core")).unwrap();
    fs::write(
        root.path().join("pyrefly.toml"),
        "search-path = [\".\"]\nsite-packages-path = [\"site_packages\"]\nreplace-imports-with-any = [\"tablelib.*\"]\n",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/tablelib/__init__.py"),
        "from tablelib.core.frame import DataFrame\n",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/tablelib/core/__init__.py"),
        "",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/tablelib/core/frame.py"),
        "class DataFrame:\n    \"\"\"Two-dimensional table.\"\"\"\n    def head(self, n: int = 5) -> \"DataFrame\":\n        \"\"\"Return the first n rows.\"\"\"\n        return self\n",
    )
    .unwrap();
    fs::write(
        root.path().join("main.py"),
        "from tablelib import DataFrame\n\ndf = DataFrame()\ndf.head(3)\nx: int = df\ndf.nonexistent()\n",
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(ide_types_for_replaced_imports())
        .unwrap();
    interaction.client.did_open("main.py");

    // Type checking keeps replaced imports as Any (no diagnostics on df).
    interaction
        .client
        .diagnostic("main.py")
        .expect_response(json!({"items": [], "kind": "full"}))
        .unwrap();

    interaction
        .client
        .hover("main.py", 2, 6)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| {
                text.contains("DataFrame")
                    && !text.contains("Unknown")
                    && text.contains(CHECKED_AS_ANY)
            })
        })
        .unwrap();
    interaction
        .client
        .hover("main.py", 3, 4)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| {
                text.contains("(method) head: def head(  # checked as Any\n")
                    && text.contains(
                        "Checked as `Any` by `replace-imports-with-any = [\"tablelib.*\"]`",
                    )
            })
        })
        .unwrap();
    interaction
        .client
        .hover("main.py", 4, 0)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| text.contains("int") && !text.contains(CHECKED_AS_ANY))
        })
        .unwrap();
    interaction
        .client
        .signature_help("main.py", 3, 8)
        .expect_response_with(|help| {
            help.is_some_and(|h| {
                h.signatures.iter().any(|sig| {
                    sig.label.contains("n: int")
                        && serde_json::to_string(&sig.documentation)
                            .unwrap()
                            .contains("checked as Any")
                })
            })
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn hover_and_signature_help_for_replace_untyped_imports_with_any() {
    let root = TempDir::new().unwrap();
    fs::create_dir_all(root.path().join("site_packages/untyped_pkg")).unwrap();
    fs::write(
        root.path().join("pyrefly.toml"),
        "search-path = [\".\"]\nsite-packages-path = [\"site_packages\"]\nreplace-untyped-imports-with-any = [\"untyped_pkg.*\"]\n[errors]\nuntyped-import = false\n",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/untyped_pkg/__init__.py"),
        "from untyped_pkg.sub import Widget\n",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/untyped_pkg/sub.py"),
        "class Widget:\n    \"\"\"An untyped widget.\"\"\"\n    def render(self, width: int) -> str:\n        \"\"\"Render the widget.\"\"\"\n        return \"\"\n",
    )
    .unwrap();
    fs::write(
        root.path().join("main.py"),
        "from untyped_pkg import Widget\n\nw = Widget()\nw.render(10)\nx: int = w\nw.nonexistent()\n",
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(ide_types_for_replaced_imports())
        .unwrap();
    interaction.client.did_open("main.py");

    // Type checking keeps untyped replaced imports as Any.
    interaction
        .client
        .diagnostic("main.py")
        .expect_response(json!({"items": [], "kind": "full"}))
        .unwrap();

    interaction
        .client
        .hover("main.py", 2, 5)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| {
                text.contains("Widget")
                    && !text.contains("Unknown")
                    && text.contains(
                        "Checked as `Any` by `replace-untyped-imports-with-any = [\"untyped_pkg.*\"]`",
                    )
            })
        })
        .unwrap();
    interaction
        .client
        .hover("main.py", 3, 3)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| text.contains("def render("))
        })
        .unwrap();
    interaction
        .client
        .signature_help("main.py", 3, 9)
        .expect_response_with(|help| {
            help.is_some_and(|h| {
                h.signatures
                    .iter()
                    .any(|sig| sig.label.contains("width: int"))
            })
        })
        .unwrap();

    interaction.shutdown().unwrap();
}

/// A recheck that holds the commit lock leaves the committed checker `State` behind an edit, so
/// the comparison must use a checker transaction with the same open-file contents. Otherwise
/// the edited local below would get a false `# checked as int` note.
#[test]
fn hover_compares_with_edited_buffer_during_recheck() {
    let root = TempDir::new().unwrap();
    fs::create_dir_all(root.path().join("site_packages/tablelib")).unwrap();
    fs::write(
        root.path().join("pyrefly.toml"),
        "search-path = [\".\"]\nsite-packages-path = [\"site_packages\"]\nreplace-imports-with-any = [\"tablelib.*\"]\n",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/tablelib/__init__.py"),
        "class DataFrame: ...\n",
    )
    .unwrap();
    fs::write(root.path().join("other.py"), "x: int = 1\n").unwrap();
    fs::write(
        root.path().join("dep.py"),
        "from other import x\n\ny: int = x\n",
    )
    .unwrap();
    fs::write(
        root.path().join("main.py"),
        "from tablelib import DataFrame\n\nframe = DataFrame()\nvalue = 1\n",
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            configuration: Some(Some(
                json!([{"pyrefly": {"displayTypeErrors": "force-on"}}]),
            )),
            workspace_folders: Some(vec![(
                "root".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            file_watch: true,
            ..ide_types_for_replaced_imports()
        })
        .unwrap();
    let dep_path = root.path().join("dep.py");
    interaction.client.did_open("dep.py");
    interaction
        .client
        .expect_publish_diagnostics_eventual_error_count(dep_path.clone(), 0)
        .unwrap();
    interaction.client.did_open("main.py");
    interaction
        .client
        .expect_publish_diagnostics_eventual_error_count(root.path().join("main.py"), 0)
        .unwrap();

    // Hold a recheck before its commit, then edit `main.py` while it holds the commit lock.
    // The recheck changes a closed file, so only its streamed diagnostics for `dep.py` can
    // report the new error.
    interaction.do_not_commit_next_recheck();
    fs::write(root.path().join("other.py"), "x: str = ''\n").unwrap();
    interaction.client.file_modified("other.py");
    interaction
        .client
        .expect_publish_diagnostics_eventual_error_count(dep_path, 1)
        .unwrap();
    interaction.client.did_change(
        "main.py",
        "from tablelib import DataFrame\n\nframe = DataFrame()\nvalue = 'text'\n",
    );

    interaction
        .client
        .hover("main.py", 3, 0)
        .expect_hover_response_with_markup(|value| {
            value.is_some_and(|text| {
                text.contains("(variable) value: Literal['text']") && !text.contains("checked as")
            })
        })
        .unwrap();

    interaction.continue_recheck();
    interaction.shutdown().unwrap();
}

/// Type checking gives one `Any` signature for a replaced callee, so every overload that the
/// replacement-free `State` shows needs the note, not only the first.
#[test]
fn signature_help_marks_every_overload_of_a_replaced_callee() {
    let root = TempDir::new().unwrap();
    fs::create_dir_all(root.path().join("site_packages/tablelib")).unwrap();
    fs::write(
        root.path().join("pyrefly.toml"),
        "search-path = [\".\"]\nsite-packages-path = [\"site_packages\"]\nreplace-imports-with-any = [\"tablelib\"]\n",
    )
    .unwrap();
    fs::write(
        root.path().join("site_packages/tablelib/__init__.py"),
        "from typing import overload\n\n@overload\ndef read(x: int) -> int: ...\n@overload\ndef read(x: str) -> str: ...\ndef read(x): return x\n",
    )
    .unwrap();
    fs::write(
        root.path().join("main.py"),
        "import tablelib\n\ntablelib.read(1)\n",
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(ide_types_for_replaced_imports())
        .unwrap();
    interaction.client.did_open("main.py");
    interaction
        .client
        .signature_help("main.py", 2, 14)
        .expect_response_with(|help| {
            help.is_some_and(|h| {
                h.signatures.len() == 2
                    && h.signatures.iter().all(|sig| {
                        serde_json::to_string(&sig.documentation)
                            .unwrap()
                            .contains("checked as Any")
                    })
            })
        })
        .unwrap();
    interaction.shutdown().unwrap();
}

/// Starts a server with the replacement-free `State` and file watching on, for a root whose
/// `pyrefly.toml` replaces `tablelib` imports and whose files the caller has already written.
/// The receiver reports when the server applies an input change to both `State`s.
fn replaced_library_server(
    root: &TempDir,
) -> (LspInteraction, Receiver<Arc<RecordedTelemetryEvent>>) {
    let telemetry = TestTelemetry::new();
    let telemetry_events = telemetry.subscribe();
    let mut interaction = LspInteraction::new_with_args(LspInteractionArgs {
        telemetry: Box::new(telemetry),
        ..Default::default()
    });
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            file_watch: true,
            ..ide_types_for_replaced_imports()
        })
        .unwrap();
    interaction.client.did_open("main.py");
    (interaction, telemetry_events)
}

/// Writes `pyrefly.toml`, which replaces `tablelib` imports and reads site packages from
/// `site_packages`, and the given files under `root`.
fn write_replaced_library_files(root: &TempDir, files: &[(&str, &str)]) {
    fs::write(
        root.path().join("pyrefly.toml"),
        "search-path = [\".\"]\nsite-packages-path = [\"site_packages\"]\nreplace-imports-with-any = [\"tablelib.*\"]\n",
    )
    .unwrap();
    for (path, contents) in files {
        let path = root.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
}

/// Checks that hover on the call `head(1)` on line 3 of `main.py` satisfies `check`.
fn expect_head_hover(interaction: &LspInteraction, check: impl Fn(Option<&str>) -> bool) {
    interaction
        .client
        .hover("main.py", 2, 1)
        .expect_hover_response_with_markup(check)
        .unwrap();
}

/// The replacement-free `State` keeps what routed requests solved, so every disk change to a
/// replaced module, from `didSave` or from a file watcher, must reach it as well as the checker
/// `State`.
#[test]
fn hover_on_replaced_import_sees_disk_changes() {
    let root = TempDir::new().unwrap();
    let library = "site_packages/tablelib/__init__.py";
    write_replaced_library_files(
        &root,
        &[
            (library, "def head(n: int) -> None: ...\n"),
            ("main.py", "from tablelib import head\n\nhead(1)\n"),
        ],
    );
    let (interaction, telemetry_events) = replaced_library_server(&root);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: int"))
    });

    fs::write(root.path().join(library), "def head(n: str) -> None: ...\n").unwrap();
    interaction.client.did_save(library);
    wait_for_disk_invalidation(&telemetry_events);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: str"))
    });

    fs::write(
        root.path().join(library),
        "def head(n: bytes) -> None: ...\n",
    )
    .unwrap();
    interaction.client.file_modified(library);
    wait_for_watcher_invalidation(&telemetry_events);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: bytes"))
    });

    interaction.shutdown().unwrap();
}

/// A change to a module that the replaced module imports must also reach the replacement-free
/// `State`, which is the only `State` that solves either module.
#[test]
fn hover_on_replaced_import_sees_changes_to_its_dependencies() {
    let root = TempDir::new().unwrap();
    let implementation = "site_packages/tablelib/_impl.py";
    write_replaced_library_files(
        &root,
        &[
            (
                "site_packages/tablelib/__init__.py",
                "from tablelib._impl import head\n",
            ),
            (implementation, "def head(n: int) -> None: ...\n"),
            ("main.py", "from tablelib import head\n\nhead(1)\n"),
        ],
    );
    let (interaction, telemetry_events) = replaced_library_server(&root);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: int"))
    });

    fs::write(
        root.path().join(implementation),
        "def head(n: str) -> None: ...\n",
    )
    .unwrap();
    interaction.client.file_modified(implementation);
    wait_for_watcher_invalidation(&telemetry_events);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: str"))
    });

    interaction.shutdown().unwrap();
}

/// Creating and deleting a replaced module changes which modules exist, so the replacement-free
/// `State` must drop what it found before, not only what it loaded.
#[test]
fn hover_on_replaced_import_sees_created_and_deleted_modules() {
    let root = TempDir::new().unwrap();
    let library = "site_packages/tablelib/extra.py";
    write_replaced_library_files(
        &root,
        &[
            ("site_packages/tablelib/__init__.py", ""),
            ("main.py", "from tablelib.extra import head\n\nhead(1)\n"),
        ],
    );
    let (interaction, telemetry_events) = replaced_library_server(&root);
    expect_head_hover(&interaction, |text| {
        text.is_none_or(|t| !t.contains("n: int"))
    });

    fs::write(root.path().join(library), "def head(n: int) -> None: ...\n").unwrap();
    interaction.client.file_created(library);
    wait_for_watcher_invalidation(&telemetry_events);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: int"))
    });

    fs::remove_file(root.path().join(library)).unwrap();
    interaction.client.file_deleted(library);
    wait_for_watcher_invalidation(&telemetry_events);
    expect_head_hover(&interaction, |text| {
        text.is_none_or(|t| !t.contains("n: int"))
    });

    interaction.shutdown().unwrap();
}

/// The replacement-free `State` builds its configs from the same files as the checker `State`, so a
/// config change that moves the site packages must reach it too.
#[test]
fn hover_on_replaced_import_sees_config_changes() {
    let root = TempDir::new().unwrap();
    write_replaced_library_files(
        &root,
        &[
            (
                "site_packages/tablelib/__init__.py",
                "def head(n: int) -> None: ...\n",
            ),
            (
                "other_site_packages/tablelib/__init__.py",
                "def head(n: str) -> None: ...\n",
            ),
            ("main.py", "from tablelib import head\n\nhead(1)\n"),
        ],
    );
    let (interaction, telemetry_events) = replaced_library_server(&root);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: int"))
    });

    fs::write(
        root.path().join("pyrefly.toml"),
        "search-path = [\".\"]\nsite-packages-path = [\"other_site_packages\"]\nreplace-imports-with-any = [\"tablelib.*\"]\n",
    )
    .unwrap();
    interaction.client.file_modified("pyrefly.toml");
    wait_for_watcher_invalidation(&telemetry_events);
    expect_head_hover(&interaction, |text| {
        text.is_some_and(|t| t.contains("n: str"))
    });

    interaction.shutdown().unwrap();
}
