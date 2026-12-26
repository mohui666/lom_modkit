//! Portable typed templates, and explicitly linked in-project excerpts.
//! Links refer to authored steps; the player still only receives ordinary v3
//! flow. A local edit or an unexpected entry never gets overwritten by sync.
use super::*;
use crate::project::Project;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub row: usize,
    pub key: String,
    pub name: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub steps: Vec<Value>,
    pub params: Vec<Parameter>,
}
impl Template {
    pub fn options(&self) -> Result<BTreeMap<String, Value>> {
        let mut out = BTreeMap::new();
        let mut positions = BTreeSet::new();
        for p in &self.params {
            let n = self.steps.get(p.row).context("模板行已不存在。")?;
            let val = n.get(&p.key).context("模板字段已不存在。")?;
            let name = p.name.trim();
            ensure!(
                !name.is_empty()
                    && name.chars().count() <= 64
                    && !name.chars().any(char::is_control),
                "参数名需为 1–64 字。"
            );
            ensure!(positions.insert((p.row, &p.key)), "同一字段不能重复指定。");
            ensure!(
                simple_step(n)
                    && editable_scalar(text(n, "type"), &p.key)
                    && (val.is_string() || val.is_boolean() || val.is_number()),
                "请使用步骤中的简单参数。"
            );
            if let Some(other) = out.insert(name.to_owned(), val.clone()) {
                ensure!(
                    std::mem::discriminant(val) == std::mem::discriminant(&other),
                    "参数 {name} 绑定了类型不同的字段。"
                );
            }
        }
        Ok(out)
    }
    pub fn bind(&self, args: &BTreeMap<String, Value>) -> Result<Vec<Value>> {
        let defaults = self.options()?;
        ensure!(
            defaults.len() == args.len() && defaults.keys().eq(args.keys()),
            "缺少参数或模板已变化。"
        );
        let mut nodes = self.steps.clone();
        ensure!(
            !nodes.is_empty() && nodes.iter().all(simple_step),
            "模板必须是连续的普通步骤。"
        );
        for p in &self.params {
            let arg = &args[p.name.trim()];
            ensure!(
                std::mem::discriminant(arg) == std::mem::discriminant(&nodes[p.row][&p.key]),
                "{} 的参数类型不正确。",
                p.name
            );
            nodes[p.row][&p.key] = arg.clone();
        }
        Ok(nodes)
    }
}

pub fn fragment_content(s: &Value, a: usize, b: usize) -> Result<Vec<Value>> {
    let ns = check_range(s, a, b)?;
    let mut out = vec![];
    for (offset, n) in ns[a..=b].iter().enumerate() {
        let i = a + offset;
        ensure!(
            simple_step(n),
            "第 {} 步含分支、结束或脚本，不能作为线性片段。",
            i + 1
        );
        ensure!(
            i == b || follows_next(n) || n["goto"] == ns[i + 1]["id"],
            "第 {} 步会跳出选段，请先检查连线。",
            i + 1
        );
        let mut clean = n.clone();
        let m = clean.as_object_mut().context("步骤不是对象。")?;
        for f in ["_editor", "id", "goto", "inherit_dialog"] {
            m.remove(f);
        }
        out.push(clean);
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Fragment {
    pub name: String,
    pub first: String,
    pub last: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub baseline: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub key: String,
    pub chapter: String,
    pub data: Fragment,
}
impl Link {
    pub fn original(&self) -> bool {
        self.data.source.is_empty()
    }
    pub fn range(&self, s: &Value) -> Result<(usize, usize)> {
        let ns = rows(s)?;
        let a = ns
            .iter()
            .position(|n| id(n) == self.data.first)
            .context("片段首步被删除或改名，请解除旧关联后重新指定。")?;
        let b = ns
            .iter()
            .position(|n| id(n) == self.data.last)
            .context("片段末步被删除或改名，请解除旧关联后重新指定。")?;
        ensure!(a <= b, "片段首尾次序已变化。");
        Ok((a, b))
    }
    pub fn read(&self, p: &Project) -> Result<Vec<Value>> {
        let s = p.stories.get(&self.chapter).context("来源章已不存在。")?;
        let (a, b) = self.range(s)?;
        fragment_content(s, a, b)
    }
}
pub fn fragments(p: &Project) -> Vec<Link> {
    let mut out = vec![];
    for (sid, v) in &p.stories {
        for (key, row) in v["_editor"]["linked_passages"]
            .as_object()
            .into_iter()
            .flatten()
        {
            if let Ok(data) = serde_json::from_value(row.clone()) {
                out.push(Link {
                    key: key.clone(),
                    chapter: sid.clone(),
                    data,
                });
            }
        }
    }
    out
}
fn digest(block: &[Value]) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(block)?)))
}
pub fn link(s: &mut Value, a: usize, b: usize, name: &str, source: &str) -> Result<String> {
    ensure!(
        s.get("vanilla_import").is_none(),
        "原版来源请先提取演出，再建立公共片段。"
    );
    ensure!(
        !name.trim().is_empty()
            && name.chars().count() <= 80
            && !name.chars().any(char::is_control),
        "请填写 1–80 字的片段名。"
    );
    let ns = rows(s)?;
    let block = fragment_content(s, a, b)?;
    let known = &s["_editor"]["linked_passages"];
    ensure!(
        known.is_null() || known.is_object(),
        "片段目录格式有误，请先检查。"
    );
    for meta in known.as_object().into_iter().flat_map(|map| map.values()) {
        let first = ns.iter().position(|n| n["id"] == meta["first"]);
        let last = ns.iter().position(|n| n["id"] == meta["last"]);
        if let Some((left, right)) = first.zip(last) {
            ensure!(
                right < a || left > b,
                "与现有片段「{}」重叠，请先解除关联。",
                text(meta, "name")
            );
        }
    }
    let info = Fragment {
        name: name.trim().into(),
        first: id(&ns[a]).into(),
        last: id(&ns[b]).into(),
        source: source.into(),
        baseline: digest(&block)?,
    };
    let key = uuid::Uuid::new_v4().simple().to_string();
    s["_editor"]["linked_passages"][&key] = serde_json::to_value(info)?;
    Ok(key)
}
pub fn unlink(s: &mut Value, key: &str) -> Result<()> {
    let obj = s
        .pointer_mut("/_editor/linked_passages")
        .and_then(Value::as_object_mut)
        .context("公共片段已不存在。")?;
    ensure!(obj.remove(key).is_some(), "片段已取消共享。");
    Ok(())
}

#[derive(Debug, Clone)]
pub struct SyncTarget {
    pub link: Link,
    pub local_changes: bool,
    pub up_to_date: bool,
    pub count: usize,
}
pub fn sync_targets(p: &Project, source: &Link) -> Result<Vec<SyncTarget>> {
    let links = fragments(p);
    ensure!(
        source.original() && links.iter().filter(|l| l.key == source.key).count() == 1,
        "来源不唯一或已被复制，请先解除重复关联。"
    );
    let body = source.read(p)?;
    let mut out = vec![];
    for instance in links.into_iter().filter(|l| l.data.source == source.key) {
        let current = instance.read(p)?;
        let local_changes = digest(&current)? != instance.data.baseline;
        out.push(SyncTarget {
            link: instance,
            local_changes,
            up_to_date: body == current,
            count: current.len(),
        });
    }
    Ok(out)
}

pub fn sync(p: &Project, source: &Link, chosen: &BTreeSet<(String, String)>) -> Result<Edits> {
    let mut edits = Edits::default();
    let template = source.read(p)?;
    let mut total = 0;
    for target in sync_targets(p, source)? {
        let item = target.link;
        if !chosen.contains(&(item.chapter.clone(), item.key.clone())) {
            continue;
        }
        total += 1;
        let s = edits.chapter(p, &item.chapter)?;
        let (a, b) = item.range(s)?;
        ensure!(
            !target.local_changes || target.up_to_date,
            "{} / {} 已独立修改，请先解除关联以保留本地版本。",
            item.chapter,
            item.data.first
        );
        ensure!(s.get("vanilla_import").is_none(), "不能自动同步原版整章。");
        let ns = rows(s)?;
        let next = ns[b].get("goto").cloned();
        let mut ids: BTreeSet<_> = ns.iter().map(|n| id(n).to_owned()).collect();
        ids.extend(parked_ids(s).map(str::to_owned));
        let mut seq = 1;
        let mut block = template.clone();
        for (i, n) in block.iter_mut().enumerate() {
            if a + i <= b {
                let prev = &ns[a + i];
                ensure!(
                    prev["type"] == n["type"],
                    "{} 的第 {} 步类型不同，请先脱离同步以免遗失本地参数。",
                    item.chapter,
                    a + i + 1
                );
                n["id"] = prev["id"].clone();
                if let Some(ed) = prev.get("_editor") {
                    n["_editor"] = ed.clone();
                }
            } else {
                n["id"] = json!(next_id(&mut ids, "linked", &mut seq)?);
            }
        }
        if a + block.len() <= b {
            let gone = &ns[a + block.len()..=b];
            let mut protected = BTreeSet::new();
            if let Some(ed) = s["_editor"].as_object() {
                for (k, v) in ed {
                    if k != "linked_passages" {
                        protect_strings(v, &mut protected);
                    }
                }
            }
            ensure!(
                !gone
                    .iter()
                    .any(|n| n.get("_editor").is_some() || protected.contains(id(n))),
                "{} 末尾有标记或测试引用，请先核对。",
                item.chapter
            );
        }
        let last = block.last_mut().context("空片段不能用于同步。")?;
        if let Some(go) = next {
            last["goto"] = go;
        }
        let last_id = last["id"].clone();
        rows_mut(s)?.splice(a..=b, block);
        let definition = &mut s["_editor"]["linked_passages"][&item.key];
        definition["last"] = last_id;
        definition["baseline"] = json!(digest(&template)?);
    }
    ensure!(
        !chosen.is_empty() && total == chosen.len(),
        "关联列表已变化，请重新查看。"
    );
    Ok(edits)
}
