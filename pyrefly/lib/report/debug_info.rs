/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

use pyrefly_build::handle::Handle;
use pyrefly_python::module_name::ModuleName;
use pyrefly_python::module_path::ModulePath;
use pyrefly_types::env::TypeEnv;
use pyrefly_util::display::DisplayWithCtx;
use pyrefly_util::prelude::SliceExt;
use pyrefly_util::visit::VisitMut;
use serde::Deserialize;
use serde::Serialize;

use crate::alt::answers::AnswerEntry;
use crate::alt::answers::AnswerTable;
use crate::alt::answers::Answers;
use crate::alt::answers::SolutionsEntry;
use crate::alt::answers::SolutionsTable;
use crate::binding::binding::Keyed;
use crate::binding::bindings::BindingEntry;
use crate::binding::bindings::BindingTable;
use crate::binding::table::TableKeyed;
use crate::error::collector::CollectedErrors;
use crate::state::state::Transaction;
use crate::table_for_each;

pub(crate) fn debug_info(
    transaction: &Transaction,
    handles: &[Handle],
    is_javascript: bool,
) -> String {
    fn f(transaction: &Transaction, handles: &[Handle]) -> Option<Vec<Arc<Answers>>> {
        handles.iter().map(|x| transaction.get_answers(x)).collect()
    }

    let owned = f(transaction, handles).expect("Everything to be computed for debug info");
    let errors = transaction.get_errors(handles).collect_errors();
    let type_envs = handles.map(|handle| transaction.type_env(handle));
    let debug_info = DebugInfo::new(
        &owned
            .iter()
            .zip(&type_envs)
            .map(|(x, env)| (x.bindings().module(), &**x, env as &dyn TypeEnv))
            .collect::<Vec<_>>(),
        &errors,
    );
    let mut output = serde_json::to_string(&debug_info).unwrap();

    // It's super handy to be able to diff the output, which we can do most easily if each binding is on its own line.
    // Doing that with Serde isn't possible (you can make it pretty, or you can make it compact, but not pretty on weird metrics),
    // therefore we mangle the code after with string manipulation.
    output = output
        .replace("{\"key\":", "\n{\"key\":")
        .replace("],\"errors\":", "\n],\"errors\":");

    if is_javascript {
        output = format!("var data = {output}");
    }
    output
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DebugInfo {
    /// Keyed by the path of each module, in sorted order. Several files can have the same module
    /// name: a `.py` file and its `.pyi`, or the files outside every search path, which are all
    /// `__unknown__`.
    modules: BTreeMap<String, Module>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Module {
    name: ModuleName,
    bindings: Vec<Binding>,
    errors: Vec<Error>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Binding {
    key: String,
    location: String,
    binding: String,
    result: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Error {
    location: String,
    message: String,
}

impl DebugInfo {
    pub(crate) fn new(
        modules: &[(&pyrefly_python::module::Module, &Answers, &dyn TypeEnv)],
        errors: &CollectedErrors,
    ) -> Self {
        fn f<K: Keyed>(
            _t: &AnswerEntry<K>,
            module_info: &pyrefly_python::module::Module,
            answers: &Answers,
            env: &dyn TypeEnv,
            res: &mut Vec<Binding>,
        ) where
            BindingTable: TableKeyed<K, Value = BindingEntry<K>>,
            AnswerTable: TableKeyed<K, Value = AnswerEntry<K>>,
            SolutionsTable: TableKeyed<K, Value = SolutionsEntry<K>>,
        {
            let bindings = answers.bindings();
            for idx in bindings.keys::<K>() {
                let key = bindings.idx_to_key(idx);
                res.push(Binding {
                    key: module_info.display(key).to_string(),
                    location: module_info
                        .display_range(K::range_with(idx, bindings))
                        .to_string(),
                    binding: bindings.get(idx).display_with(bindings).to_string(),
                    result: match answers.get_idx(idx) {
                        None => "None".to_owned(),
                        Some(v) => {
                            let mut r = (*v).clone();
                            r.visit_mut(&mut |t| {
                                answers.solver().expand_mut(t, env);
                            });
                            r.display_with(env).to_string()
                        }
                    },
                })
            }
        }

        let mut errors_by_module: HashMap<&ModulePath, Vec<Error>> = HashMap::new();
        for error in errors.ordinary.iter().chain(&errors.directives) {
            errors_by_module
                .entry(error.path())
                .or_default()
                .push(Error {
                    location: error.display_range().to_string(),
                    message: error.msg().to_owned(),
                });
        }

        Self {
            modules: modules
                .iter()
                .map(|(module_info, answers, env)| {
                    let mut res = Vec::new();
                    table_for_each!(answers.table(), |t| f(
                        t,
                        module_info,
                        answers,
                        *env,
                        &mut res
                    ));
                    (
                        module_info.path().to_string(),
                        Module {
                            name: module_info.name(),
                            bindings: res,
                            // A module without diagnostics has no entry.
                            errors: errors_by_module
                                .remove(module_info.path())
                                .unwrap_or_default(),
                        },
                    )
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use dupe::Dupe;

    use super::*;
    use crate::test::util::TestEnv;

    #[test]
    fn test_debug_info_lists_every_file_of_a_module_name() {
        let mut env = TestEnv::new();
        env.add_with_path("foo", "foo.py", "x = 1\n");
        env.add_with_path("foo", "foo.pyi", "x: int\n");
        let sys_info = env.sys_info();
        let (state, _) = env.to_state();
        let handle = |path: &str| {
            Handle::new(
                ModuleName::from_str("foo"),
                ModulePath::memory(PathBuf::from(path)),
                sys_info.dupe(),
            )
        };
        let (source, stub) = (handle("foo.py"), handle("foo.pyi"));
        let transaction = state.transaction();
        let forward = debug_info(&transaction, &[source.dupe(), stub.dupe()], false);
        let backward = debug_info(&transaction, &[stub, source], false);
        assert_eq!(forward, backward);
        for path in ["in-memory foo.py", "in-memory foo.pyi"] {
            assert!(
                forward.contains(&format!("\"{path}\"")),
                "debug info should list `{path}`:\n{forward}"
            );
        }
    }

    #[test]
    fn test_debug_info_includes_parse_errors() {
        let (state, handle) = TestEnv::one("main", "1 +\n").to_state();
        let output = debug_info(&state.transaction(), &[handle("main")], false);
        assert!(
            output.contains("Parse error"),
            "debug info should report the parse error:\n{output}"
        );
    }
}
