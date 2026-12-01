//! Query files and templating.
//!
//! A `.sql` file may declare sweep parameters in header comments and use
//! `{{name}}` placeholders:
//!
//! ```sql
//! -- @param t = 1,10,100
//! SELECT ... WHERE l_partkey % 10000 < {{t}}
//! ```
//!
//! Each combination of parameter values becomes one variant, named
//! `stem[t=10]`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub type BoxError = Box<dyn std::error::Error>;

#[derive(Debug, Clone)]
pub struct Query {
    /// File stem, e.g. `join_fanout`.
    pub stem: String,
    /// Parameter assignment, e.g. `f=4` (empty for plain queries).
    pub params: String,
    pub sql: String,
}

impl Query {
    /// `stem` or `stem[params]`.
    pub fn name(&self) -> String {
        if self.params.is_empty() {
            self.stem.clone()
        } else {
            format!("{}[{}]", self.stem, self.params)
        }
    }
}

/// Parse `--param name=v1,v2` overrides.
pub fn parse_overrides(raw: &[String]) -> Result<BTreeMap<String, Vec<String>>, BoxError> {
    let mut out = BTreeMap::new();
    for r in raw {
        let (name, values) = r
            .split_once('=')
            .ok_or_else(|| format!("--param {r}: expected name=v1,v2,..."))?;
        out.insert(name.trim().to_string(), split_values(values));
    }
    Ok(out)
}

fn split_values(s: &str) -> Vec<String> {
    s.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
}

/// Expand one query file into its variants.
fn expand(
    stem: &str,
    text: &str,
    overrides: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<Query>, BoxError> {
    // Declared parameters, in declaration order.
    let mut params: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim().strip_prefix("--") else { continue };
        let Some(decl) = rest.trim().strip_prefix("@param") else { continue };
        let (name, values) = decl
            .split_once('=')
            .ok_or_else(|| format!("{stem}: malformed @param line: {line}"))?;
        let name = name.trim().to_string();
        let values = overrides.get(&name).cloned().unwrap_or_else(|| split_values(values));
        if values.is_empty() {
            return Err(format!("{stem}: @param {name} has no values").into());
        }
        params.push((name, values));
    }

    // Cartesian product of the parameter values.
    let mut combos: Vec<Vec<(&str, &str)>> = vec![Vec::new()];
    for (name, values) in &params {
        combos = combos
            .into_iter()
            .flat_map(|c| {
                values.iter().map(move |v| {
                    let mut c = c.clone();
                    c.push((name.as_str(), v.as_str()));
                    c
                })
            })
            .collect();
    }

    combos
        .into_iter()
        .map(|combo| {
            let mut sql = text.to_string();
            for (name, value) in &combo {
                sql = sql.replace(&format!("{{{{{name}}}}}"), value);
            }
            if let Some(pos) = sql.find("{{") {
                let end = sql[pos..].find("}}").map_or(sql.len(), |e| pos + e + 2);
                return Err(format!("{stem}: undeclared placeholder {}", &sql[pos..end]).into());
            }
            let params = combo.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join(",");
            Ok(Query { stem: stem.to_string(), params, sql })
        })
        .collect()
}

/// Load every `.sql` file in `dir`, expand templates, and keep the variants
/// selected by `filter` (each entry is a stem, selecting all its variants,
/// or an exact variant name). An empty filter keeps everything.
pub fn load(dir: &Path, filter: &[String], overrides: &BTreeMap<String, Vec<String>>) -> Result<Vec<Query>, BoxError> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "sql") {
            let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
            files.push((stem, fs::read_to_string(&path)?));
        }
    }
    files.sort();

    let mut all = Vec::new();
    for (stem, text) in &files {
        all.extend(expand(stem, text, overrides)?);
    }
    if filter.is_empty() {
        return Ok(all);
    }
    let mut out = Vec::new();
    for want in filter {
        let matched: Vec<_> = all.iter().filter(|q| &q.stem == want || &q.name() == want).cloned().collect();
        if matched.is_empty() {
            return Err(format!("query {want} not found in {}", dir.display()).into());
        }
        out.extend(matched);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_cartesian_product_in_declaration_order() {
        let text = "-- @param a = 1,2\n-- @param b = x\nSELECT {{a}}, '{{b}}'";
        let qs = expand("q", text, &BTreeMap::new()).unwrap();
        let names: Vec<_> = qs.iter().map(Query::name).collect();
        assert_eq!(names, ["q[a=1,b=x]", "q[a=2,b=x]"]);
        assert!(qs[1].sql.ends_with("SELECT 2, 'x'"));
    }

    #[test]
    fn plain_query_has_no_params() {
        let qs = expand("q", "SELECT 1", &BTreeMap::new()).unwrap();
        assert_eq!(qs.len(), 1);
        assert_eq!(qs[0].name(), "q");
    }

    #[test]
    fn override_replaces_declared_values() {
        let ov = parse_overrides(&["f=16,32".into()]).unwrap();
        let qs = expand("j", "-- @param f = 1,2\nSELECT {{f}}", &ov).unwrap();
        let names: Vec<_> = qs.iter().map(Query::name).collect();
        assert_eq!(names, ["j[f=16]", "j[f=32]"]);
    }

    #[test]
    fn undeclared_placeholder_is_an_error() {
        assert!(expand("q", "SELECT {{nope}}", &BTreeMap::new()).is_err());
    }
}
