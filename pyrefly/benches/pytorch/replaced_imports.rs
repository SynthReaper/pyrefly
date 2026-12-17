/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

//! Warm hover latency on a name from a module that `replace-imports-with-any` replaces,
//! with the `ideTypesForReplacedImports` initialization option off and on. With the option
//! on, the hover reads the replacement-free `State`. Each server opens and checks
//! `torch/_inductor/ir.py`, and answers one hover, before the first sample, so the samples
//! measure warm hovers only. The `pytorch_replaced_imports_memory` target reports the memory
//! and the latency of the first hover.

use std::time::Duration;

use criterion::Criterion;
use criterion::criterion_group;

use crate::common::hover_sympy_expr;
use crate::common::open_ir;
use crate::common::pytorch_root_or_skip;

fn replaced_imports(c: &mut Criterion) {
    let Some(root) = pytorch_root_or_skip() else {
        return;
    };
    let mut group = c.benchmark_group("pytorch_replaced_imports");
    group.sample_size(20);
    group.measurement_time(Duration::from_secs(10));
    for (name, ide_types_for_replaced_imports) in [("hover_off", false), ("hover_on", true)] {
        let mut interaction = None;
        group.bench_function(name, |b| {
            let interaction = interaction.get_or_insert_with(|| {
                let interaction = open_ir(&root, ide_types_for_replaced_imports);
                hover_sympy_expr(&interaction, ide_types_for_replaced_imports);
                interaction
            });
            b.iter(|| hover_sympy_expr(interaction, ide_types_for_replaced_imports));
        });
        if let Some(interaction) = interaction {
            interaction.shutdown().unwrap();
        }
    }
    group.finish();
}

criterion_group!(benches, replaced_imports);
