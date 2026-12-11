use std::collections::HashMap;

use super::{CycleMode, SourceMap};

/// A mixed component still rejects cycles. Within homogeneous converted Lua
/// or homogeneous untyped package Lua, deferred imports can break a cycle.
pub(super) fn find_cycle(
    files: &HashMap<usize, SourceMap>,
    postorder: &[usize],
) -> Option<Vec<usize>> {
    let (component_of, allows_deferred) = import_components(files, postorder);
    let mut graph = vec![Vec::new(); files.len()];
    for (&from, file) in files {
        let component = component_of[from];
        graph[from].extend(
            file.imports
                .iter()
                .filter(|edge| {
                    component_of[edge.target] == component
                        && (!allows_deferred[component] || !edge.deferred)
                })
                .map(|edge| edge.target),
        );
        graph[from].sort_unstable_by_key(|id| &files[id].path);
    }
    let mut roots: Vec<_> = (0..graph.len())
        .filter(|&id| !graph[id].is_empty())
        .collect();
    roots.sort_unstable_by_key(|id| &files[id].path);
    let mut states = vec![Visit::New; files.len()];
    let mut active = Vec::new();
    roots
        .into_iter()
        .find_map(|root| visit(root, &graph, &mut states, &mut active))
}

/// Walk the reversed graph in reverse finishing order of the original DFS.
fn import_components(
    files: &HashMap<usize, SourceMap>,
    postorder: &[usize],
) -> (Vec<usize>, Vec<bool>) {
    let mut reversed = vec![Vec::new(); files.len()];
    for (&from, file) in files {
        for edge in &file.imports {
            reversed[edge.target].push(from);
        }
    }

    let mut component_of = vec![usize::MAX; files.len()];
    let mut allows_deferred = Vec::new();
    let mut pending = Vec::new();
    for &root in postorder.iter().rev() {
        if component_of[root] != usize::MAX {
            continue;
        }
        let component = allows_deferred.len();
        let mode = files[&root].cycle_mode;
        let mut homogeneous_untyped = mode != CycleMode::Checked;
        pending.push(root);
        while let Some(id) = pending.pop() {
            if component_of[id] == usize::MAX {
                component_of[id] = component;
                homogeneous_untyped &= files[&id].cycle_mode == mode;
                pending.extend(&reversed[id]);
            }
        }
        allows_deferred.push(homogeneous_untyped);
    }
    (component_of, allows_deferred)
}

#[derive(Clone, Copy)]
enum Visit {
    New,
    Active(usize),
    Done,
}

fn visit(
    id: usize,
    graph: &[Vec<usize>],
    states: &mut [Visit],
    active: &mut Vec<usize>,
) -> Option<Vec<usize>> {
    match states[id] {
        Visit::Done => return None,
        Visit::Active(start) => {
            let mut cycle = active[start..].to_vec();
            cycle.push(id);
            return Some(cycle);
        }
        Visit::New => {}
    }
    states[id] = Visit::Active(active.len());
    active.push(id);
    for &child in &graph[id] {
        if let Some(cycle) = visit(child, graph, states, active) {
            return Some(cycle);
        }
    }
    active.pop();
    states[id] = Visit::Done;
    None
}
