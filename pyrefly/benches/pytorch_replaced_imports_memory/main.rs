/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

//! Memory and first-hover latency of the replacement-free `State` on the pinned PyTorch
//! checkout, as files that use `sympy` are opened one after another. The pin's config
//! replaces `sympy` with `Any`. For each file, the report gives the RSS after the file is
//! opened and checked, which only the checker `State` does, and after the first hover on a
//! `sympy` name in it, which with the `ideTypesForReplacedImports` option on reads the
//! replacement-free `State`.
//!
//! The first argument picks the mode: `on` (the default), `off` (the option off, as a
//! baseline), or `no-replacements` (the option off and the replacements removed from the
//! config, so that the checker `State` solves `sympy`, the alternative to the option).
//!
//! A standalone binary rather than a criterion benchmark, for the same reason as
//! `pytorch_memory`: RSS is a property of the process, so other benchmarks in the same
//! process would inflate it. Run each mode in its own process. The `pytorch` criterion
//! benchmark times warm hovers with the option off and on (`pytorch_replaced_imports`).
//!
//! Run with
//! `buck2 run @fbcode//mode/opt fbcode//pyrefly/pyrefly:pytorch_replaced_imports_memory_bench -- <mode>`
//! or `cargo bench -p pyrefly --bench pytorch_replaced_imports_memory -- <mode>`.

#[path = "../pytorch/common.rs"]
#[expect(
    dead_code,
    reason = "shared with the criterion benches, which use helpers this binary does not"
)]
mod common;

use std::env::args;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process;
use std::time::Instant;

use pyrefly_bench_harness::Rss;

use crate::common::IR;
use crate::common::SYMPY_EXPR_COL;
use crate::common::SYMPY_EXPR_LINE;
use crate::common::hover_replaced_import;
use crate::common::open_and_check;
use crate::common::open_ir;
use crate::common::pytorch_root_or_skip;

/// Files that use `sympy` through different parts of PyTorch, each with the
/// position (0-indexed) of `Expr` in a use of `sympy.Expr`, or of the imported
/// `Expr` in `IR`.
const FILES: &[(&str, u32, u32)] = &[
    (IR, SYMPY_EXPR_LINE, SYMPY_EXPR_COL),
    ("torch/_inductor/scheduler.py", 221, 71),
    ("torch/_inductor/lowering.py", 291, 69),
    ("torch/_inductor/codegen/triton.py", 171, 35),
    ("torch/fx/experimental/symbolic_shapes.py", 268, 36),
];

/// What the run measures, chosen by the first command-line argument.
#[derive(Clone, Copy)]
enum Mode {
    /// `ideTypesForReplacedImports` on, with the pin's import replacements:
    /// hovers read the replacement-free `State`.
    On,
    /// The option off, with the pin's import replacements: the checker `State`
    /// alone, and hovers show `Unknown`.
    Off,
    /// The option off, with the import replacements removed from the config:
    /// the checker `State` solves `sympy` itself.
    NoReplacements,
}

impl Mode {
    fn parse(arg: Option<String>) -> Self {
        match arg.as_deref() {
            None | Some("on") => Self::On,
            Some("off") => Self::Off,
            Some("no-replacements") => Self::NoReplacements,
            Some(other) => panic!("unknown mode `{other}`: expected on, off or no-replacements"),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Off => "off",
            Self::NoReplacements => "no_replacements",
        }
    }
}

/// A copy of the checkout whose `pyrefly.toml` has no import replacements. Every
/// other entry of the root is a symlink into the checkout, so only the config is
/// copied.
#[cfg(unix)]
fn without_import_replacements(root: &Path) -> PathBuf {
    let copy =
        std::env::temp_dir().join(format!("pyrefly-pytorch-no-replacements-{}", process::id()));
    fs::create_dir_all(&copy).unwrap();
    for entry in fs::read_dir(root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "pyrefly.toml" {
            std::os::unix::fs::symlink(entry.path(), copy.join(entry.file_name())).unwrap();
        }
    }
    let config: String = fs::read_to_string(root.join("pyrefly.toml"))
        .unwrap()
        .lines()
        .filter(|line| {
            !line.starts_with("replace-imports-with-any")
                && !line.starts_with("replace-untyped-imports-with-any")
        })
        .map(|line| format!("{line}\n"))
        .collect();
    fs::write(copy.join("pyrefly.toml"), config).unwrap();
    copy
}

#[cfg(not(unix))]
fn without_import_replacements(_root: &Path) -> PathBuf {
    panic!("the no-replacements mode needs symlinks, which this benchmark creates only on Unix")
}

fn report(mode: Mode, label: &str) {
    if let Some(rss) = Rss::sample() {
        println!(
            "pytorch_replaced_imports[{}]: {label} current_rss_kB={} peak_rss_kB={}",
            mode.label(),
            rss.current_kb,
            rss.peak_kb,
        );
    }
}

fn main() {
    let mode = Mode::parse(args().nth(1));
    let Some(root) = pytorch_root_or_skip() else {
        return;
    };
    let copy = matches!(mode, Mode::NoReplacements).then(|| without_import_replacements(&root));
    let interaction = open_ir(copy.as_deref().unwrap_or(&root), matches!(mode, Mode::On));
    // Hovers show the real `sympy` types unless `sympy` stays replaced and the
    // option is off.
    let real_types = !matches!(mode, Mode::Off);

    for (i, &(file, line, column)) in FILES.iter().enumerate() {
        // `open_ir` already opened `IR`.
        if i > 0 {
            open_and_check(&interaction, file);
        }
        report(mode, &format!("after_open_{file}"));

        let start = Instant::now();
        hover_replaced_import(&interaction, file, line, column, real_types);
        println!(
            "pytorch_replaced_imports[{}]: first_hover_{file}={:?}",
            mode.label(),
            start.elapsed(),
        );
        report(mode, &format!("after_hover_{file}"));
    }

    interaction.shutdown().unwrap();
    if let Some(copy) = copy {
        fs::remove_dir_all(copy).unwrap();
    }
}
