//! Quick, offline data profiling for the data-analysis agent: CSV/TSV/JSON → column statistics.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;

use crate::{Error, Result};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnProfile {
    pub name: String,
    /// number | text | empty
    pub kind: String,
    pub count: usize,
    pub missing: usize,
    pub unique: usize,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub mean: Option<f64>,
    pub top_values: Vec<(String, usize)>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataProfile {
    pub rows: usize,
    pub columns: Vec<ColumnProfile>,
    pub sample: Vec<Vec<String>>,
}

const MAX_ROWS: usize = 200_000;

fn profile_rows(header: Vec<String>, rows: &[Vec<String>]) -> DataProfile {
    let mut columns = Vec::new();
    for (ci, name) in header.iter().enumerate() {
        let mut nums: Vec<f64> = Vec::new();
        let (mut missing, mut count) = (0usize, 0usize);
        let mut freq: HashMap<&str, usize> = HashMap::new();
        for r in rows {
            let v = r.get(ci).map(|s| s.trim()).unwrap_or("");
            if v.is_empty() {
                missing += 1;
                continue;
            }
            count += 1;
            if let Ok(n) = v.replace(',', "").parse::<f64>() {
                if n.is_finite() {
                    nums.push(n);
                }
            }
            *freq.entry(v).or_default() += 1;
        }
        let numeric = count > 0 && nums.len() * 10 >= count * 9;
        let mut top: Vec<(String, usize)> = freq
            .iter()
            .map(|(k, v)| (k.chars().take(60).collect(), *v))
            .collect();
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        top.truncate(5);
        columns.push(ColumnProfile {
            name: if name.is_empty() {
                format!("column_{}", ci + 1)
            } else {
                name.clone()
            },
            kind: if count == 0 {
                "empty"
            } else if numeric {
                "number"
            } else {
                "text"
            }
            .into(),
            count,
            missing,
            unique: freq.len(),
            min: numeric.then(|| nums.iter().copied().fold(f64::INFINITY, f64::min)),
            max: numeric.then(|| nums.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
            mean: numeric.then(|| nums.iter().sum::<f64>() / nums.len() as f64),
            top_values: if numeric { vec![] } else { top },
        });
    }
    DataProfile {
        rows: rows.len(),
        columns,
        sample: rows.iter().take(5).cloned().collect(),
    }
}

/// Profiles CSV (`,`) or TSV (tab) text; the first row is the header.
pub fn profile_csv(text: &str) -> Result<DataProfile> {
    let delim = if text
        .lines()
        .next()
        .is_some_and(|l| l.matches('\t').count() > l.matches(',').count())
    {
        b'\t'
    } else {
        b','
    };
    let mut rows = crate::rag::loaders::parse_csv(text.trim_start_matches('\u{feff}'), delim);
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    if rows.len() < 2 {
        return Err(Error::Invalid(
            "need a header row and at least one data row".into(),
        ));
    }
    let header = rows.remove(0);
    rows.truncate(MAX_ROWS);
    Ok(profile_rows(header, &rows))
}

/// Profiles a JSON array of flat objects (or JSON Lines).
pub fn profile_json(text: &str) -> Result<DataProfile> {
    let value: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => Value::Array(
            text.lines()
                .filter(|l| !l.trim().is_empty())
                .map(serde_json::from_str)
                .collect::<std::result::Result<_, _>>()?,
        ),
    };
    let items = value
        .as_array()
        .ok_or_else(|| Error::Invalid("expected a JSON array of objects".into()))?;
    let mut header: Vec<String> = Vec::new();
    for it in items.iter().take(MAX_ROWS) {
        for k in it.as_object().into_iter().flat_map(|o| o.keys()) {
            if !header.contains(k) {
                header.push(k.clone());
            }
        }
    }
    if header.is_empty() {
        return Err(Error::Invalid("no objects with fields found".into()));
    }
    let rows: Vec<Vec<String>> = items
        .iter()
        .take(MAX_ROWS)
        .map(|it| {
            header
                .iter()
                .map(|k| match it.get(k) {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(v) => v.to_string(),
                })
                .collect()
        })
        .collect();
    Ok(profile_rows(header, &rows))
}

/// Markdown table of the profile, for the model.
pub fn render_profile(p: &DataProfile) -> String {
    let mut s = format!("{} rows, {} columns\n\n| column | type | values | missing | unique | min | max | mean / top values |\n|---|---|---|---|---|---|---|---|\n", p.rows, p.columns.len());
    let f = |v: Option<f64>| {
        v.map(|x| {
            format!("{x:.4}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        })
        .unwrap_or_default()
    };
    for c in &p.columns {
        let extra = if c.kind == "number" {
            f(c.mean)
        } else {
            c.top_values
                .iter()
                .map(|(v, n)| format!("{v} ({n})"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {} |\n",
            c.name,
            c.kind,
            c.count,
            c.missing,
            c.unique,
            f(c.min),
            f(c.max),
            extra.replace('|', "/")
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_profile_types_and_stats() {
        let p = profile_csv(
            "name,age,city\nAsha,30,Pune\nRavi,40,Pune\nMeena,,Delhi\n\"Doe, J\",50,Pune\n",
        )
        .unwrap();
        assert_eq!(p.rows, 4);
        let age = &p.columns[1];
        assert_eq!(
            (age.kind.as_str(), age.count, age.missing),
            ("number", 3, 1)
        );
        assert_eq!(
            (age.min, age.max, age.mean),
            (Some(30.0), Some(50.0), Some(40.0))
        );
        let city = &p.columns[2];
        assert_eq!(city.kind, "text");
        assert_eq!(city.top_values[0], ("Pune".to_string(), 3));
        assert_eq!(p.columns[0].unique, 4, "quoted comma stays in one cell");
        let md = render_profile(&p);
        assert!(md.contains("| age | number | 3 | 1 | 3 | 30 | 50 | 40 |"));
    }

    #[test]
    fn tsv_and_errors() {
        let p = profile_csv("a\tb\n1\t2\n3\t4\n").unwrap();
        assert_eq!(p.columns.len(), 2);
        assert!(profile_csv("only header\n").is_err());
        assert!(profile_csv("").is_err());
    }

    #[test]
    fn json_array_and_lines() {
        let p = profile_json(r#"[{"x":1,"y":"a"},{"x":3,"y":"a","z":true}]"#).unwrap();
        assert_eq!(
            p.columns
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            vec!["x", "y", "z"]
        );
        assert_eq!(p.columns[0].mean, Some(2.0));
        assert_eq!(p.columns[2].missing, 1);
        assert_eq!(profile_json("{\"x\":1}\n{\"x\":2}\n").unwrap().rows, 2);
        assert!(profile_json("{\"x\":1}").is_err());
        assert!(profile_json("[1,2]").is_err());
    }
}
