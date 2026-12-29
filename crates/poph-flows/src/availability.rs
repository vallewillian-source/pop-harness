use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{Component, Ir};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Availability {
    pub reachable: bool,
    pub guaranteed: BTreeSet<String>,
    pub possible: BTreeSet<String>,
}

impl Availability {
    pub fn is_guaranteed(&self, path: &str) -> bool {
        self.guaranteed.contains(path)
    }

    pub fn is_possible(&self, path: &str) -> bool {
        self.possible.contains(path)
    }
}

struct Edge {
    from: String,
    to: String,
    requires: Vec<String>,
    available: Vec<String>,
}

pub fn availability(ir: &Ir) -> BTreeMap<String, Availability> {
    let mut edges: Vec<Edge> = Vec::new();
    for step in &ir.steps {
        let available: Vec<String> = step
            .fields
            .iter()
            .map(|field| format!("{}.{}", step.id, field.id))
            .collect();
        for action in &step.actions {
            if let Some(target) = action.goes_to.is_open() {
                edges.push(Edge {
                    from: step.id.clone(),
                    to: target.to_owned(),
                    requires: action
                        .requires
                        .iter()
                        .map(|required| format!("{}.{required}", step.id))
                        .collect(),
                    available: available.clone(),
                });
            }
        }
    }
    for decision in &ir.decisions {
        for destination in [&decision.then, &decision.otherwise] {
            if let Some(target) = destination.is_open() {
                edges.push(Edge {
                    from: decision.id.clone(),
                    to: target.to_owned(),
                    requires: Vec::new(),
                    available: Vec::new(),
                });
            }
        }
    }
    for component in &ir.components {
        if let Some(target) = component.goes_to().is_open() {
            edges.push(Edge {
                from: component.id().to_owned(),
                to: target.to_owned(),
                requires: Vec::new(),
                available: Vec::new(),
            });
        }
    }

    let step_ids: BTreeSet<&str> = ir.steps.iter().map(|step| step.id.as_str()).collect();
    let start = ir.start.as_str();
    let mut reachable: BTreeSet<String> = BTreeSet::new();
    if step_ids.contains(start) {
        let mut pending = vec![start.to_owned()];
        while let Some(node) = pending.pop() {
            if !reachable.insert(node.clone()) {
                continue;
            }
            for edge in &edges {
                if edge.from == node {
                    pending.push(edge.to.clone());
                }
            }
        }
    }

    let mut possible: BTreeMap<String, BTreeSet<String>> = reachable
        .iter()
        .map(|node| (node.clone(), BTreeSet::new()))
        .collect();
    loop {
        let mut changed = false;
        for edge in &edges {
            if !reachable.contains(&edge.from) || !reachable.contains(&edge.to) {
                continue;
            }
            let mut next = possible.get(&edge.from).cloned().unwrap_or_default();
            next.extend(edge.available.iter().cloned());
            let target = possible.entry(edge.to.clone()).or_default();
            let before = target.len();
            target.extend(next);
            if target.len() != before {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let universe: BTreeSet<String> = ir
        .steps
        .iter()
        .flat_map(|step| {
            step.fields
                .iter()
                .map(move |field| format!("{}.{}", step.id, field.id))
        })
        .collect();
    let mut guaranteed: BTreeMap<String, BTreeSet<String>> = reachable
        .iter()
        .map(|node| {
            (
                node.clone(),
                if node == start {
                    BTreeSet::new()
                } else {
                    universe.clone()
                },
            )
        })
        .collect();
    loop {
        let mut changed = false;
        for node in &reachable {
            if node == start {
                continue;
            }
            let mut intersection: Option<BTreeSet<String>> = None;
            for edge in edges
                .iter()
                .filter(|edge| &edge.to == node && reachable.contains(&edge.from))
            {
                let mut from = guaranteed.get(&edge.from).cloned().unwrap_or_default();
                from.extend(edge.requires.iter().cloned());
                intersection = Some(match intersection {
                    Some(accumulated) => accumulated.intersection(&from).cloned().collect(),
                    None => from,
                });
            }
            let Some(next) = intersection else {
                continue;
            };
            if guaranteed.get(node) != Some(&next) {
                guaranteed.insert(node.clone(), next);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let mut result: BTreeMap<String, Availability> = BTreeMap::new();
    for component in &ir.components {
        let Component::SendDocument { id, .. } = component;
        result.entry(id.clone()).or_insert_with(|| {
            if reachable.contains(id.as_str()) {
                Availability {
                    reachable: true,
                    guaranteed: guaranteed.get(id.as_str()).cloned().unwrap_or_default(),
                    possible: possible.get(id.as_str()).cloned().unwrap_or_default(),
                }
            } else {
                Availability::default()
            }
        });
    }
    result
}
