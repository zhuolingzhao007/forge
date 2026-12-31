//! Strongly-connected components and topological layers for module dependency arrows.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use forge_protocol::graph::{CodeMapEdge, CodeMapEdgeKind};

struct Tarjan<'a> {
    adj: &'a BTreeMap<String, BTreeSet<String>>,
    index: usize,
    indices: HashMap<String, usize>,
    lowlink: HashMap<String, usize>,
    stack: Vec<String>,
    on_stack: HashSet<String>,
    sccs: Vec<Vec<String>>,
}

impl<'a> Tarjan<'a> {
    fn visit(&mut self, v: &str) {
        let idx = self.index;
        self.index += 1;
        self.indices.insert(v.to_string(), idx);
        self.lowlink.insert(v.to_string(), idx);
        self.stack.push(v.to_string());
        self.on_stack.insert(v.to_string());

        let neighbors: Vec<String> = self
            .adj
            .get(v)
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        for w in neighbors {
            if !self.indices.contains_key(&w) {
                self.visit(&w);
                let v_low = *self.lowlink.get(v).unwrap_or(&idx);
                let w_low = *self.lowlink.get(&w).unwrap_or(&v_low);
                self.lowlink.insert(v.to_string(), v_low.min(w_low));
            } else if self.on_stack.contains(&w) {
                let v_low = *self.lowlink.get(v).unwrap_or(&idx);
                let w_idx = *self.indices.get(&w).unwrap_or(&v_low);
                self.lowlink.insert(v.to_string(), v_low.min(w_idx));
            }
        }

        if self.lowlink.get(v) == self.indices.get(v) {
            let mut comp = Vec::new();
            while let Some(w) = self.stack.pop() {
                self.on_stack.remove(&w);
                let done = w == v;
                comp.push(w);
                if done {
                    break;
                }
            }
            comp.sort();
            self.sccs.push(comp);
        }
    }
}

fn rank_of_scc(scc: usize, scc_edges: &[BTreeSet<usize>], memo: &mut [Option<u32>]) -> u32 {
    if let Some(r) = memo[scc] {
        return r;
    }
    let value = if scc_edges[scc].is_empty() {
        0
    } else {
        let mut best = 0u32;
        for &next in &scc_edges[scc] {
            best = best.max(rank_of_scc(next, scc_edges, memo));
        }
        best + 1
    };
    memo[scc] = Some(value);
    value
}

/// Returns `(layer, cyclic)` per node. Layer 0 is leftmost (callers); foundations get larger layers,
/// and every edge between different SCCs satisfies `layer(from) < layer(to)`. Nodes inside an SCC of
/// size >= 2 are marked `cyclic`.
pub(super) fn compute_layers_and_cycles(
    adj: &BTreeMap<String, BTreeSet<String>>,
) -> (HashMap<String, u32>, HashMap<String, bool>) {
    let mut tarjan = Tarjan {
        adj,
        index: 0,
        indices: HashMap::new(),
        lowlink: HashMap::new(),
        stack: Vec::new(),
        on_stack: HashSet::new(),
        sccs: Vec::new(),
    };
    for id in adj.keys() {
        if !tarjan.indices.contains_key(id) {
            tarjan.visit(id);
        }
    }

    let mut node_to_scc: HashMap<String, usize> = HashMap::new();
    for (idx, comp) in tarjan.sccs.iter().enumerate() {
        for id in comp {
            node_to_scc.insert(id.clone(), idx);
        }
    }

    let mut scc_edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); tarjan.sccs.len()];
    for (from, targets) in adj {
        let from_scc = node_to_scc[from];
        for to in targets {
            let to_scc = node_to_scc[to];
            if from_scc != to_scc {
                scc_edges[from_scc].insert(to_scc);
            }
        }
    }

    let mut memo = vec![None; tarjan.sccs.len()];
    let mut ranks = Vec::with_capacity(tarjan.sccs.len());
    let mut max_rank = 0u32;
    for scc in 0..tarjan.sccs.len() {
        let r = rank_of_scc(scc, &scc_edges, &mut memo);
        max_rank = max_rank.max(r);
        ranks.push(r);
    }

    let mut layers = HashMap::new();
    let mut cyclic = HashMap::new();
    for (id, &scc) in &node_to_scc {
        layers.insert(id.clone(), max_rank.saturating_sub(ranks[scc]));
        cyclic.insert(id.clone(), tarjan.sccs[scc].len() >= 2);
    }
    (layers, cyclic)
}

pub(super) fn pair_set_to_edges(
    weights: &BTreeMap<(String, String), BTreeSet<(String, String)>>,
    kind: CodeMapEdgeKind,
    layers: &HashMap<String, u32>,
) -> Vec<CodeMapEdge> {
    let mut out = Vec::new();
    for ((from, to), pairs) in weights {
        let (Some(lf), Some(lt)) = (layers.get(from), layers.get(to)) else {
            continue;
        };
        if lf >= lt {
            continue;
        }
        out.push(CodeMapEdge {
            from: from.clone(),
            to: to.clone(),
            kind,
            weight: pairs.len().min(u32::MAX as usize) as u32,
        });
    }
    out
}

pub(super) fn sort_edges(edges: &mut [CodeMapEdge]) {
    edges.sort_by(|a, b| {
        a.from
            .cmp(&b.from)
            .then_with(|| a.to.cmp(&b.to))
            .then_with(|| (a.kind as u8).cmp(&(b.kind as u8)))
    });
}
