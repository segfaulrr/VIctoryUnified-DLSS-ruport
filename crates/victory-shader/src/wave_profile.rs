//! Opt-in wave32 routes for compute programs replayed on the user's device.
//! The local profile includes the native part identity because a modified part
//! can retain the original container's header digest.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::dxbc::{Container, FourCC};
use crate::native::{NativeProgram, StageIo, native_programs};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Collector,
    Widen,
    KeepBranches,
}

impl Route {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "collector" => Some(Self::Collector),
            "widen" => Some(Self::Widen),
            "keep-branches" => Some(Self::KeepBranches),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rule {
    size: usize,
    crc: u32,
    threads: [u32; 3],
    route: Route,
}

fn parse(profile: &str) -> Option<HashMap<u128, Rule>> {
    let mut rules = HashMap::new();
    for row in profile.split(|c: char| c.is_ascii_whitespace() || c == ';').filter(|s| !s.is_empty()) {
        let mut fields = row.split(':');
        let route = Route::parse(fields.next()?)?;
        let digest = fields.next()?;
        if digest.len() != 32 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let key = u128::from_str_radix(digest, 16).ok()?;
        let rule = Rule {
            route,
            size: fields.next()?.parse().ok()?,
            crc: u32::from_str_radix(fields.next()?, 16).ok()?,
            threads: [fields.next()?.parse().ok()?, fields.next()?.parse().ok()?, fields.next()?.parse().ok()?],
        };
        if fields.next().is_some() || rules.insert(key, rule).is_some_and(|old| old != rule) {
            return None;
        }
    }
    Some(rules)
}

impl Rule {
    fn accepts(&self, data: &[u8], threads: [u32; 3]) -> bool {
        self.threads == threads && self.size == data.len() && self.crc == zlib_rs::crc32::crc32(0, data)
    }
}

pub(crate) fn selected(container: &Container<'_>, native: &NativeProgram) -> Option<Route> {
    let StageIo::Cs(cs) = native.io else { return None };
    static RULES: OnceLock<HashMap<u128, Rule>> = OnceLock::new();
    let rules = RULES.get_or_init(|| {
        let value = std::env::var("VICTORY_REPLAYED_WAVE_RULES").unwrap_or_default();
        parse(&value).unwrap_or_else(|| {
            eprintln!("invalid VICTORY_REPLAYED_WAVE_RULES; using the standard wave routes");
            HashMap::new()
        })
    });
    let rule = rules.get(&u128::from_be_bytes(container.digest))?;
    rule.accepts(container.part(FourCC::DXIL)?.data, cs.threads).then_some(rule.route)
}

/// Build a profile row from a privately supplied DXBC. The caller chooses
/// the lowering whose output they verified against independent expected data.
pub fn describe(mode: &str, bytes: &[u8]) -> Result<String, Box<dyn std::error::Error>> {
    let route = Route::parse(mode).ok_or("expected collector, widen or keep-branches")?;
    let container = Container::parse(bytes)?;
    let part = container.part(FourCC::DXIL).ok_or("missing native DXIL part")?;
    let programs = native_programs(part.data)?;
    let [program] = programs.as_slice() else { return Err("expected one native program".into()) };
    let StageIo::Cs(cs) = program.io else { return Err("expected a compute shader".into()) };
    if !program.wave64 {
        return Err("expected a wave64 shader".into());
    }
    if route == Route::Collector && (cs.threads != [1024, 1, 1] || cs.lds_bytes() != 32 * 1024) {
        return Err("collector route requires the verified workgroup and LDS layout".into());
    }
    let digest = u128::from_be_bytes(container.digest);
    let size = part.data.len();
    let crc = zlib_rs::crc32::crc32(0, part.data);
    let [x, y, z] = cs.threads;
    Ok(format!("{mode}:{digest:032x}:{size}:{crc:08x}:{x}:{y}:{z}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_match_native_bytes_and_group_and_reject_conflicts() {
        let bytes = b"synthetic program";
        let crc = zlib_rs::crc32::crc32(0, bytes);
        let row = format!("widen:{:032x}:{}:{crc:08x}:8:8:1", 7, bytes.len());
        let rules = parse(&format!("{row};\n{row}")).unwrap();
        assert_eq!(rules.len(), 1);
        let rule = rules.get(&7).unwrap();
        assert!(rule.accepts(bytes, [8, 8, 1]));
        assert!(!rule.accepts(b"synthetic prograx", [8, 8, 1]));
        assert!(!rule.accepts(bytes, [64, 1, 1]));
        assert!(parse(&format!("{row};{}", row.replace("widen", "keep-branches"))).is_none());
        assert!(parse(&format!("{row}:extra")).is_none());
        assert!(parse("").unwrap().is_empty());
    }
}
