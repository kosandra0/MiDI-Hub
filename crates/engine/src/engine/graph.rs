//! Route-graph cycle detection. An input and an output with the same name are
//! one node, because loopback devices echo what they are sent.
use super::route::{Route, BUS_PREFIX};
use crate::core::EndpointRef;
use std::collections::{HashMap, HashSet, VecDeque};

pub fn node_key(e: &EndpointRef) -> String {
    if e.id.starts_with(BUS_PREFIX) {
        return e.id.clone();
    }
    let name = e.name.trim().to_lowercase();
    if name.is_empty() {
        e.id.clone()
    } else {
        name
    }
}

/// Ids of enabled routes that lie on at least one cycle.
pub fn cyclic_routes(routes: &[Route]) -> HashSet<String> {
    let mut next: HashMap<String, Vec<String>> = HashMap::new();
    for r in routes.iter().filter(|r| r.enabled) {
        next.entry(node_key(&r.source)).or_default().push(node_key(&r.destination));
    }
    routes
        .iter()
        .filter(|r| r.enabled)
        .filter(|r| reaches(&next, &node_key(&r.destination), &node_key(&r.source)))
        .map(|r| r.id.clone())
        .collect()
}

fn reaches(next: &HashMap<String, Vec<String>>, from: &str, to: &str) -> bool {
    let mut stack = vec![from.to_string()];
    let mut seen = HashSet::new();
    while let Some(n) = stack.pop() {
        if n == to {
            return true;
        }
        if seen.insert(n.clone()) {
            stack.extend(next.get(&n).into_iter().flatten().cloned());
        }
    }
    false
}

/// Device names along a loop that includes `route`, for display.
pub fn cycle_path(routes: &[Route], route: &Route) -> Option<Vec<String>> {
    let start = node_key(&route.destination);
    let goal = node_key(&route.source);
    let mut queue = VecDeque::from([(start, vec![route.source.name.clone(), route.destination.name.clone()])]);
    let mut seen = HashSet::new();
    while let Some((node, path)) = queue.pop_front() {
        if node == goal {
            return Some(path);
        }
        if !seen.insert(node.clone()) {
            continue;
        }
        for r in routes.iter().filter(|r| r.enabled && r.id != route.id && node_key(&r.source) == node) {
            let mut p = path.clone();
            p.push(r.destination.name.clone());
            queue.push_back((node_key(&r.destination), p));
        }
    }
    None
}
