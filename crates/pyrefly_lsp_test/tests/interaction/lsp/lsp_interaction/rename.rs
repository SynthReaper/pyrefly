/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use lsp_types::PrepareRenameRequest;
use lsp_types::RenameRequest;
use lsp_types::Uri;
use pyrefly_lsp_test::IndexingMode;
use pyrefly_lsp_test::LspArgs;
use pyrefly_lsp_test::object_model::InitializeSettings;
use pyrefly_lsp_test::object_model::LspInteraction;
use pyrefly_lsp_test::object_model::LspInteractionArgs;
use serde_json::json;
use tempfile::TempDir;

use crate::test::util::get_test_files_root;

#[test]
fn test_rename_constructor_call_renames_class() {
    let root = TempDir::new().unwrap();
    let path = root.path().join("main.py");
    std::fs::write(
        &path,
        r#"from typing import Protocol

class WorkbookAction(Protocol):
    def __call__(self, value: int) -> None: ...

class FooAction(WorkbookAction):
    def __init__(self, sheet_name: str) -> None:
        self.sheet_name = sheet_name

    def __call__(self, value: int) -> None:
        print(f"FooAction: {value} on sheet {self.sheet_name}")

FooAction("test")
"#,
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("main.py");

    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {"uri": Uri::from_file_path(&path).unwrap().to_string()},
            "position": {"line": 12, "character": 1},
            "newName": "BarAction"
        }))
        .expect_response(json!({
            "changes": {
                Uri::from_file_path(&path).unwrap().to_string(): [
                    {
                        "newText": "BarAction",
                        "range": {
                            "start": {"line": 5, "character": 6},
                            "end": {"line": 5, "character": 15}
                        }
                    },
                    {
                        "newText": "BarAction",
                        "range": {
                            "start": {"line": 12, "character": 0},
                            "end": {"line": 12, "character": 9}
                        }
                    }
                ]
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_prepare_rename() {
    let root = get_test_files_root();
    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().join("basic"));
    interaction
        .initialize(InitializeSettings::default())
        .unwrap();

    interaction.client.did_open("foo.py");

    let path = root.path().join("basic/foo.py");

    interaction
        .client
        .send_request::<PrepareRenameRequest>(json!({
            "textDocument": {
                "uri": Uri::from_file_path(&path).unwrap().to_string()
            },
            "position": {
                "line": 6,
                "character": 16
            }
        }))
        .expect_response(json!({
            "start": {"line": 6, "character": 16},
            "end": {"line": 6, "character": 19},
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

/// Rename cannot edit a library, so from a use of a name that it imports, it gives the import an
/// alias, and from the name in the import, it refuses.
#[test]
fn test_rename_third_party_symbol_in_venv() {
    let root = get_test_files_root();
    let root_path = root.path().join("rename_third_party");
    let scope_uri = Uri::from_file_path(root_path.clone()).unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root_path.clone());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![("test".to_owned(), scope_uri.clone())]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();

    let user_code = Uri::from_file_path(root_path.join("user_code.py"))
        .unwrap()
        .to_string();
    interaction.client.did_open("user_code.py");

    // `external_function` in `external_result = external_function()`.
    let mut params = json!({
        "textDocument": {"uri": user_code},
        "position": {"line": 14, "character": 25},
        "newName": "renamed",
    });
    let range = json!({
        "start": {"line": 14, "character": 22},
        "end": {"line": 14, "character": 39},
    });
    interaction
        .client
        .send_request::<PrepareRenameRequest>(params.clone())
        .expect_response(range.clone())
        .unwrap();
    let after_import = json!({"line": 5, "character": 45});
    interaction
        .client
        .send_request::<RenameRequest>(params.clone())
        .expect_response(json!({
            "changes": {
                user_code: [
                    {
                        "newText": " as renamed",
                        "range": {"start": after_import, "end": after_import},
                    },
                    {"newText": "renamed", "range": range},
                ],
            }
        }))
        .unwrap();

    // `external_function` in `from third_party_lib import external_function`.
    params["position"] = json!({"line": 5, "character": 30});
    let refusal = json!({
        "code": -32600,
        "message": "Cannot rename `external_function`: the import would no longer find it, so rename a use of `external_function` to give it an alias in this file",
        "data": null,
    });
    interaction
        .client
        .send_request::<PrepareRenameRequest>(params.clone())
        .expect_response_error(refusal.clone())
        .unwrap();
    interaction
        .client
        .send_request::<RenameRequest>(params)
        .expect_response_error(refusal)
        .unwrap();

    interaction.shutdown().unwrap();
}

/// Rename cannot edit the bundled stub of `dict`, so it refuses to rename `B.keys`, which overrides
/// `dict.keys`. The refusal tells the user which member blocks the rename.
#[test]
fn test_rename_override_of_bundled_member_is_refused() {
    let root = TempDir::new().unwrap();
    let path = root.path().join("main.py");
    std::fs::write(
        &path,
        "class B(dict):\n    def keys(self): return super().keys()\n",
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("main.py");

    let text_document = json!({"uri": Uri::from_file_path(&path).unwrap().to_string()});
    let position = json!({"line": 1, "character": 8});
    interaction
        .client
        .send_request::<PrepareRenameRequest>(json!({
            "textDocument": text_document,
            "position": position,
        }))
        .expect_response_error(json!({
            "code": -32600,
            "message": "Cannot rename `keys`: it overrides `dict.keys`, which is outside the project",
            "data": null,
        }))
        .unwrap();
    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": text_document,
            "position": position,
            "newName": "renamed",
        }))
        .expect_response_error(json!({
            "code": -32600,
            "message": "Cannot rename `keys`: it overrides `dict.keys`, which is outside the project",
            "data": null,
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

/// Rename refuses an override of `dict.keys` in `lib.py`, which the editor has not opened, from a
/// use of it in `main.py`.
#[test]
fn test_rename_override_of_bundled_member_in_unopened_file() {
    let root = TempDir::new().unwrap();
    std::fs::write(
        root.path().join("lib.py"),
        "class B(dict):\n    def keys(self): return super().keys()\n",
    )
    .unwrap();
    let main = root.path().join("main.py");
    std::fs::write(&main, "from lib import B\nB().keys()\n").unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("main.py");

    interaction
        .client
        .send_request::<PrepareRenameRequest>(json!({
            "textDocument": {"uri": Uri::from_file_path(&main).unwrap().to_string()},
            "position": {"line": 1, "character": 5},
        }))
        .expect_response_error(json!({
            "code": -32600,
            "message": "Cannot rename `keys`: it overrides `dict.keys`, which is outside the project",
            "data": null,
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

/// The name in `import foo` is the module's, so the editor shows why rename refuses there before the
/// user types a new name. From a use of `foo`, the import gets an alias, and a file that is not open
/// imports the new name.
#[test]
fn test_rename_imported_module() {
    let root = TempDir::new().unwrap();
    let write = |file: &str, code: &str| {
        let path = root.path().join(file);
        std::fs::write(&path, code).unwrap();
        Uri::from_file_path(&path).unwrap().to_string()
    };
    write("foo.py", "x = 1\n");
    let main = write("main.py", "import foo\nfoo.x\n");
    let other = write("other.py", "from main import foo\n");

    let mut interaction = LspInteraction::new_with_args(LspInteractionArgs {
        args: LspArgs {
            indexing_mode: IndexingMode::LazyBlocking,
            ..LspInteractionArgs::default().args
        },
        ..Default::default()
    });
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("main.py");

    let refusal = json!({
        "code": -32600,
        "message": "Cannot rename `foo`: the import would no longer find it, so rename a use of `foo` to give it an alias in this file",
        "data": null,
    });
    interaction
        .client
        .send_request::<PrepareRenameRequest>(json!({
            "textDocument": {"uri": main},
            "position": {"line": 0, "character": 7},
        }))
        .expect_response_error(refusal.clone())
        .unwrap();
    // An editor can also rename without asking first.
    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {"uri": main},
            "position": {"line": 0, "character": 7},
            "newName": "bar",
        }))
        .expect_response_error(refusal)
        .unwrap();
    let edit = |new_text: &str, line: u32, start: u32, end: u32| {
        json!({
            "newText": new_text,
            "range": {
                "start": {"line": line, "character": start},
                "end": {"line": line, "character": end},
            },
        })
    };
    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {"uri": main},
            "position": {"line": 1, "character": 0},
            "newName": "bar",
        }))
        .expect_response(json!({
            "changes": {
                main: [edit(" as bar", 0, 10, 10), edit("bar", 1, 0, 3)],
                other: [edit("bar", 0, 17, 20)],
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

/// Rename refuses an imported name that has no binding: `*`, and a name that an import in code which
/// never runs or is not checked imports.
#[test]
fn test_rename_imported_name_without_binding() {
    let root = TempDir::new().unwrap();
    let write = |file: &str, code: &str| std::fs::write(root.path().join(file), code).unwrap();
    write("lib.py", "def foo(): ...\n");
    // Each file ends with an import of the name.
    let files = [
        ("star.py", "from lib import *\n"),
        ("syntax_error.py", "from lib import *, foo\n"),
        ("never.py", "if False:\n    from lib import foo\n"),
        (
            "platform.py",
            "import sys\nif sys.platform == 'none':\n    from lib import foo\n",
        ),
        (
            "version.py",
            "import sys\nif sys.version_info < (3, 0):\n    from lib import foo\n",
        ),
        (
            "not_checked.py",
            "from typing import no_type_check\n@no_type_check\ndef f():\n    from lib import foo\n",
        ),
    ];
    for (file, code) in files {
        write(file, code);
    }

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings::default())
        .unwrap();
    for (file, code) in files {
        interaction.client.did_open(file);
        let name = code.rfind("import ").unwrap() + "import ".len();
        let line_start = code[..name].rfind('\n').map_or(0, |i| i + 1);
        let params = json!({
            "textDocument": {"uri": Uri::from_file_path(root.path().join(file)).unwrap().to_string()},
            "position": {"line": code[..name].lines().count() - 1, "character": name - line_start},
            "newName": "renamed",
        });
        interaction
            .client
            .send_request::<PrepareRenameRequest>(params.clone())
            .expect_response(json!(null))
            .unwrap();
        interaction
            .client
            .send_request::<RenameRequest>(params)
            .expect_response_error(json!({
                "code": -32600,
                "message": "Third-party symbols cannot be renamed",
                "data": null,
            }))
            .unwrap();
    }

    interaction.shutdown().unwrap();
}

#[test]
fn test_rename_editable_package_symbols_is_allowed() {
    // This test verifies that symbols from editable packages CAN be renamed.
    // Editable packages (installed via `pip install -e .`) appear in both site-packages
    // AND the search_path, and should be treated like first-party code for renaming purposes.
    let root = get_test_files_root();
    let root_path = root.path().join("rename_editable_package");
    let scope_uri = Uri::from_file_path(root_path.clone()).unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root_path.clone());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![("test".to_owned(), scope_uri.clone())]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();

    let user_code = root_path.join("user_code.py");
    let editable_module = root_path.join("editable_module.py");

    interaction.client.did_open("user_code.py");
    interaction.client.did_open("editable_module.py");

    // Verify that prepareRename returns a range for editable package symbols
    interaction
        .client
        .send_request::<PrepareRenameRequest>(json!({
            "textDocument": {
                "uri": Uri::from_file_path(&user_code).unwrap().to_string()
            },
            "position": {
                "line": 14,  // Line with "editable_result = editable_function()"
                "character": 25  // Position on "editable_function"
            }
        }))
        .expect_response(json!({
            "start": {"line": 14, "character": 22},
            "end": {"line": 14, "character": 39},
        }))
        .unwrap();

    // Verify that renaming an editable package symbol succeeds
    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {
                "uri": Uri::from_file_path(&user_code).unwrap().to_string()
            },
            "position": {
                "line": 14,  // Line with "editable_result = editable_function()"
                "character": 25  // Position on "editable_function"
            },
            "newName": "new_editable_function"
        }))
        .expect_response(json!({
            "changes": {
                Uri::from_file_path(&user_code).unwrap().to_string(): [
                    {
                        "newText": "new_editable_function",
                        "range": {"start": {"line": 5, "character": 28}, "end": {"line": 5, "character": 45}}
                    },
                    {
                        "newText": "new_editable_function",
                        "range": {"start": {"line": 14, "character": 22}, "end": {"line": 14, "character": 39}}
                    },
                ],
                Uri::from_file_path(&editable_module).unwrap().to_string(): [
                    {
                        "newText": "new_editable_function",
                        "range": {"start": {"line": 6, "character": 4}, "end": {"line": 6, "character": 21}}
                    },
                ]
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_rename_editable_source_with_third_party_stub() {
    // `mylib` is an editable install, but imports of it resolve to a third-party `mylib-stubs`
    // package.
    let root = TempDir::new().unwrap();
    let site_packages = root.path().join("venv/lib/python3.12/site-packages");
    let source = root.path().join("editable_src/mylib/__init__.py");
    let stub = site_packages.join("mylib-stubs/__init__.pyi");
    let dist_info = site_packages.join("mylib-0.1.dist-info");
    let user_code = root.path().join("user.py");
    for dir in [source.parent().unwrap(), stub.parent().unwrap(), &dist_info] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(
        root.path().join("pyrefly.toml"),
        "site_package_path = [\"venv/lib/python3.12/site-packages\", \"editable_src\"]\n",
    )
    .unwrap();
    std::fs::write(&source, "def item():\n    return 1\n").unwrap();
    std::fs::write(&stub, "def item() -> int: ...\n").unwrap();
    std::fs::write(
        dist_info.join("direct_url.json"),
        json!({
            "url": Uri::from_file_path(root.path().join("editable_src")).unwrap().to_string(),
            "dir_info": {"editable": true},
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(&user_code, "from mylib import item\n\nitem()\n").unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("user.py");
    interaction
        .client
        .did_open("editable_src/mylib/__init__.py");

    // Renaming `item` would require editing the third-party stub, so it is not allowed.
    let position = json!({
        "textDocument": {"uri": Uri::from_file_path(&source).unwrap().to_string()},
        "position": {"line": 0, "character": 4},
    });
    interaction
        .client
        .send_request::<PrepareRenameRequest>(position.clone())
        .expect_response(serde_json::Value::Null)
        .unwrap();
    let mut rename = position;
    rename["newName"] = json!("renamed");
    interaction
        .client
        .send_request::<RenameRequest>(rename)
        .expect_response_error(json!({
            "code": -32600,
            "message": "Third-party symbols cannot be renamed",
            "data": null,
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_rename_editable_source_with_bundled_stub() {
    // `toml` is an editable install without `py.typed`, so imports of it resolve to the
    // typeshed stubs bundled with Pyrefly.
    let root = TempDir::new().unwrap();
    let site_packages = root.path().join("venv/lib/python3.12/site-packages");
    let source = root.path().join("editable_src/toml/decoder.py");
    let dist_info = site_packages.join("toml-0.1.dist-info");
    let user_code = root.path().join("user.py");
    for dir in [source.parent().unwrap(), &dist_info] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(
        root.path().join("pyrefly.toml"),
        "site_package_path = [\"venv/lib/python3.12/site-packages\", \"editable_src\"]\n",
    )
    .unwrap();
    std::fs::write(root.path().join("editable_src/toml/__init__.py"), "").unwrap();
    std::fs::write(&source, "def loads(s):\n    return s\n").unwrap();
    std::fs::write(
        dist_info.join("direct_url.json"),
        json!({
            "url": Uri::from_file_path(root.path().join("editable_src")).unwrap().to_string(),
            "dir_info": {"editable": true},
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        &user_code,
        "from toml.decoder import loads\n\nloads(\"\")\n",
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("user.py");
    interaction.client.did_open("editable_src/toml/decoder.py");

    // Renaming `loads` would require editing the bundled stub, so it is not allowed.
    let position = json!({
        "textDocument": {"uri": Uri::from_file_path(&source).unwrap().to_string()},
        "position": {"line": 0, "character": 4},
    });
    interaction
        .client
        .send_request::<PrepareRenameRequest>(position.clone())
        .expect_response(serde_json::Value::Null)
        .unwrap();
    let mut rename = position;
    rename["newName"] = json!("renamed");
    interaction
        .client
        .send_request::<RenameRequest>(rename)
        .expect_response_error(json!({
            "code": -32600,
            "message": "Third-party symbols cannot be renamed",
            "data": null,
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_rename_kwarg_in_unopened_file() {
    let root = get_test_files_root();
    let root_path = root.path().join("rename_kwargs_across_files");
    let scope_uri = Uri::from_file_path(root_path.clone()).unwrap();

    let mut interaction = LspInteraction::new_with_args(LspInteractionArgs {
        args: LspArgs {
            indexing_mode: IndexingMode::LazyBlocking,
            ..LspInteractionArgs::default().args
        },
        ..Default::default()
    });
    interaction.set_root(root_path.clone());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![("test".to_owned(), scope_uri.clone())]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();

    let defs = root_path.join("defs.py");
    let uses = root_path.join("uses.py");

    interaction.client.did_open("defs.py");

    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {
                "uri": Uri::from_file_path(&defs).unwrap().to_string()
            },
            "position": {
                "line": 6,
                "character": 16
            },
            "newName": "note"
        }))
        .expect_response(json!({
            "changes": {
                Uri::from_file_path(&defs).unwrap().to_string(): [
                    {
                        "newText":"note",
                        "range":{"start":{"line":6,"character":16},"end":{"line":6,"character":23}}
                    },
                    {
                        "newText":"note",
                        "range":{"start":{"line":7,"character":14},"end":{"line":7,"character":21}}
                    },
                ],
                Uri::from_file_path(&uses).unwrap().to_string(): [
                    {
                        "newText":"note",
                        "range":{"start":{"line":13,"character":31},"end":{"line":13,"character":38}}
                    },
                ]
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

/// Python looks up `__init__` by name, so rename refuses it. It does not rewrite `Person(...)` in
/// usage.py either.
#[test]
fn test_rename_dunder_init_is_refused() {
    let root = get_test_files_root();
    let root_path = root.path().join("constructor_references");
    let scope_uri = Uri::from_file_path(root_path.clone()).unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root_path.clone());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![("test".to_owned(), scope_uri.clone())]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();

    let person = root_path.join("person.py");

    interaction.client.did_open("person.py");
    interaction.client.did_open("usage.py");

    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {
                "uri": Uri::from_file_path(&person).unwrap().to_string()
            },
            "position": {
                "line": 7,
                "character": 10
            },
            "newName": "__init2__"
        }))
        .expect_response_error(json!({
            "code": -32600,
            "message": "Cannot rename `__init__`: Python looks up dunder names by name",
            "data": null,
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_rename() {
    let root = get_test_files_root();
    let root_path = root.path().join("tests_requiring_config");
    let scope_uri = Uri::from_file_path(root_path.clone()).unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root_path.clone());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![("test".to_owned(), scope_uri.clone())]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();

    let foo = root_path.join("foo.py");
    let bar = root_path.join("bar.py");
    let various_imports = root_path.join("various_imports.py");
    let with_synthetic_bindings = root_path.join("with_synthetic_bindings.py");

    interaction.client.did_open("bar.py");
    interaction.client.did_open("foo.py");
    interaction.client.did_open("various_imports.py");
    interaction.client.did_open("with_synthetic_bindings.py");

    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {
                "uri": Uri::from_file_path(&bar).unwrap().to_string()
            },
            "position": {
                "line": 10,
                "character": 1
            },
            "newName": "Baz"
        }))
        .expect_response(json!({
            "changes": {
                Uri::from_file_path(&foo).unwrap().to_string(): [
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":6,"character":16},"end":{"line":6,"character":19}}
                    },
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":8,"character":0},"end":{"line":8,"character":3}}
                    },
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":9,"character":4},"end":{"line":9,"character":7}}
                    },
                ],
                Uri::from_file_path(&various_imports).unwrap().to_string(): [
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":5,"character":16},"end":{"line":5,"character":19}}
                    },
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":5,"character":26},"end":{"line":5,"character":29}}
                    },
                ],
                Uri::from_file_path(&with_synthetic_bindings).unwrap().to_string(): [
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":5,"character":16},"end":{"character":19,"line":5}}
                    },
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":10,"character":4},"end":{"character":7,"line":10}}
                    },
                ],
                Uri::from_file_path(&bar).unwrap().to_string(): [
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":6,"character":6},"end":{"character":9,"line":6}}
                    },
                    {
                        "newText":"Baz",
                        "range":{"start":{"line":10,"character":0},"end":{"character":3,"line":10}}
                    },
                ]
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

#[test]
fn test_rename_cross_file_attribute_assignment_and_deletion() {
    let root = TempDir::new().unwrap();
    let a_path = root.path().join("a.py");
    let b_path = root.path().join("b.py");

    std::fs::write(
        &a_path,
        r#"class R:
    history: list[int]
    def __init__(self):
        self.history = []
"#,
    )
    .unwrap();

    std::fs::write(
        &b_path,
        r#"from a import R

def f(r: R, h: list[int]):
    r.history = h
    del r.history
    print(r.history)
"#,
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();

    interaction.client.did_open("a.py");
    interaction.client.did_open("b.py");

    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {"uri": Uri::from_file_path(&a_path).unwrap().to_string()},
            "position": {"line": 1, "character": 5},
            "newName": "zz"
        }))
        .expect_response(json!({
            "changes": {
                Uri::from_file_path(&a_path).unwrap().to_string(): [
                    {
                        "newText": "zz",
                        "range": {
                            "start": {"line": 1, "character": 4},
                            "end": {"line": 1, "character": 11}
                        }
                    },
                    {
                        "newText": "zz",
                        "range": {
                            "start": {"line": 3, "character": 13},
                            "end": {"line": 3, "character": 20}
                        }
                    }
                ],
                Uri::from_file_path(&b_path).unwrap().to_string(): [
                    {
                        "newText": "zz",
                        "range": {
                            "start": {"line": 3, "character": 6},
                            "end": {"line": 3, "character": 13}
                        }
                    },
                    {
                        "newText": "zz",
                        "range": {
                            "start": {"line": 4, "character": 10},
                            "end": {"line": 4, "character": 17}
                        }
                    },
                    {
                        "newText": "zz",
                        "range": {
                            "start": {"line": 5, "character": 12},
                            "end": {"line": 5, "character": 19}
                        }
                    }
                ]
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}

/// Rename from the implementation of an overloaded function also renames each `@overload`.
#[test]
fn test_rename_overloaded_function_from_implementation() {
    let root = TempDir::new().unwrap();
    let path = root.path().join("c.py");
    std::fs::write(
        &path,
        r#"from typing import overload
@overload
def g(x: int) -> int: ...
@overload
def g(x: str) -> str: ...
def g(x):
    return x
g(1)
"#,
    )
    .unwrap();

    let mut interaction = LspInteraction::new();
    interaction.set_root(root.path().to_path_buf());
    interaction
        .initialize(InitializeSettings {
            workspace_folders: Some(vec![(
                "test".to_owned(),
                Uri::from_file_path(root.path()).unwrap(),
            )]),
            configuration: Some(Some(json!([{ "indexing_mode": "lazy_blocking" }]))),
            ..Default::default()
        })
        .unwrap();
    interaction.client.did_open("c.py");

    interaction
        .client
        .send_request::<RenameRequest>(json!({
            "textDocument": {"uri": Uri::from_file_path(&path).unwrap().to_string()},
            "position": {"line": 5, "character": 4},
            "newName": "zz"
        }))
        .expect_response(json!({
            "changes": {
                Uri::from_file_path(&path).unwrap().to_string(): [
                    {"newText": "zz", "range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 5}}},
                    {"newText": "zz", "range": {"start": {"line": 4, "character": 4}, "end": {"line": 4, "character": 5}}},
                    {"newText": "zz", "range": {"start": {"line": 5, "character": 4}, "end": {"line": 5, "character": 5}}},
                    {"newText": "zz", "range": {"start": {"line": 7, "character": 0}, "end": {"line": 7, "character": 1}}}
                ]
            }
        }))
        .unwrap();

    interaction.shutdown().unwrap();
}
