//! Small vector helpers shared by memory and document retrieval.

/// Cosine similarity in [-1, 1]. Returns 0.0 for empty / mismatched / zero vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

pub fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn from_blob(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

/// Weighted reciprocal-rank fusion of ranked id lists. `k` is the usual damping constant (60).
/// Each list contributes `weight / (k + rank)`; returns ids sorted by fused score, best first.
pub fn rrf<T: Clone + Eq + std::hash::Hash>(lists: &[(f32, Vec<T>)], k: f32) -> Vec<(T, f32)> {
    use std::collections::HashMap;
    let mut scores: HashMap<T, f32> = HashMap::new();
    let mut order: Vec<T> = Vec::new();
    for (weight, list) in lists {
        for (rank, id) in list.iter().enumerate() {
            if !scores.contains_key(id) {
                order.push(id.clone());
            }
            *scores.entry(id.clone()).or_insert(0.0) += weight / (k + rank as f32 + 1.0);
        }
    }
    let mut out: Vec<(T, f32)> = order
        .into_iter()
        .map(|id| {
            let s = scores[&id];
            (id, s)
        })
        .collect();
    out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cosine_basics() {
        assert!((cosine(&[1.0, 0.0], &[1.0, 0.0]) - 1.0).abs() < 1e-6);
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-6);
        assert_eq!(cosine(&[], &[]), 0.0);
        assert_eq!(cosine(&[1.0], &[1.0, 2.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
    }
    #[test]
    fn blob_roundtrip() {
        let v = vec![0.5f32, -1.25, 3.0];
        assert_eq!(from_blob(&to_blob(&v)), v);
    }
    #[test]
    fn rrf_prefers_items_in_both_lists() {
        let out = rrf(
            &[(1.0, vec!["a", "b", "c"]), (1.0, vec!["c", "b", "d"])],
            60.0,
        );
        assert!(
            out[0].0 == "b" || out[0].0 == "c",
            "items in both lists beat single-list items"
        );
        assert_ne!(out[0].0, "a");
        assert!(out.iter().any(|(id, _)| *id == "d"));
    }
}
