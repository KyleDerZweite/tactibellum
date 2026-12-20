//! Read the observed GameRiver.Replay NRBF layout as data only.
//! No object instantiation, type loading or allocations based on wire lengths.
use crate::ReplayDocument;

#[derive(Clone, PartialEq, Eq)]
pub struct ReplayWrapper<'a> {
    pub battle_id: &'a str,
    pub version: i32,
    pub seat: i32,
    pub map_id: i32,
    /// Serialized .NET DateTime, including its kind bits.
    pub creation_time: u64,
    pub players: Vec<(u64, &'a str)>,
}

impl std::fmt::Debug for ReplayWrapper<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplayWrapper")
            .field("version", &self.version)
            .field("players", &self.players.len())
            .finish_non_exhaustive()
    }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(part)
    }
    fn expect(&mut self, bytes: &[u8]) -> Option<()> {
        self.0 = self.0.strip_prefix(bytes)?;
        Some(())
    }
    fn int(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn long(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn text(&mut self) -> Option<&'a str> {
        let mut len = 0usize;
        for shift in [0, 7, 14, 21] {
            let b = self.take(1)?[0];
            len |= usize::from(b & 127) << shift;
            if b < 128 {
                return std::str::from_utf8(self.take(len)?).ok();
            }
        }
        None
    }
    fn record(&mut self, kind: u8) -> Option<i32> {
        self.expect(&[kind])?;
        self.int()
    }
    fn class(&mut self, name: &str, members: &[&str]) -> Option<()> {
        if self.text()? != name || usize::try_from(self.int()?).ok()? != members.len() {
            return None;
        }
        for member in members {
            if self.text()? != *member {
                return None;
            }
        }
        Some(())
    }
}

impl<'a> ReplayDocument<'a> {
    /// Plain XML and unsupported wrappers yield None. Original bytes remain accessible.
    pub fn wrapper(&self) -> Option<ReplayWrapper<'a>> {
        let mut r = Reader(self.bytes());
        let root = r.record(0)?;
        r.expect(&[255, 255, 255, 255, 1, 0, 0, 0, 0, 0, 0, 0])?;
        let library = r.record(12)?;
        r.text()?.strip_prefix("GRCore,")?;
        if r.record(5)? != root {
            return None;
        }
        r.class(
            "GameRiver.Replay",
            &[
                "battleID",
                "version",
                "seat",
                "mapID",
                "playerDatas",
                "realBattleRecordData",
                "<CreateTime>k__BackingField",
            ],
        )?;
        r.expect(&[1, 0, 0, 0, 3, 1, 0, 8, 8, 8])?;
        let list = r.text()?;
        list.strip_prefix("System.Collections.Generic.List`1[[GameRiver.Replay+PlayerData,")?;
        r.expect(&[13])?;
        if r.int()? != library {
            return None;
        }
        r.record(6)?;
        let battle_id = r.text()?;
        let version = r.int()?;
        let seat = r.int()?;
        let map_id = r.int()?;
        let list_id = r.record(9)?;
        r.record(6)?;
        if r.text()?.trim_start_matches('\u{feff}') != self.xml() {
            return None;
        }
        let creation_time = r.long()?;
        if r.record(4)? != list_id {
            return None;
        }
        r.class(list, &["_items", "_size", "_version"])?;
        r.expect(&[4, 0, 0])?;
        if r.text()? != "GameRiver.Replay+PlayerData[]" || r.int()? != library {
            return None;
        }
        r.expect(&[8, 8])?;
        let items = r.record(9)?;
        let size = r.int()?;
        r.int()?;
        if !(1..=64).contains(&size) || r.record(7)? != items {
            return None;
        }
        r.expect(&[0, 1, 0, 0, 0])?;
        let capacity = r.int()?;
        r.expect(&[4])?;
        let class = "GameRiver.Replay+PlayerData";
        if capacity < size || r.text()? != class || r.int()? != library {
            return None;
        }
        let refs = (0..size).map(|_| r.record(9)).collect::<Option<Vec<_>>>()?;
        match capacity - size {
            0 => {}
            1 => r.expect(&[10])?,
            n if n <= 255 => r.expect(&[13, n as u8])?,
            n if r.record(14)? == n => {}
            _ => return None,
        }
        let mut players = Vec::new();
        let mut names = std::collections::BTreeMap::new();
        for &id in &refs {
            if players.is_empty() {
                if r.record(5)? != id {
                    return None;
                }
                r.class(class, &["id", "name"])?;
                r.expect(&[0, 1, 16])?;
                if r.int()? != library {
                    return None;
                }
            } else if r.record(1)? != id || r.int()? != refs[0] {
                return None;
            }
            let player = r.long()?;
            let name = match r.0.first()? {
                6 => {
                    let key = r.record(6)?;
                    let value = r.text()?;
                    if names.insert(key, value).is_some() {
                        return None;
                    }
                    value
                }
                // Neutral squads in FFA share an empty player name record.
                9 => *names.get(&r.record(9)?)?,
                _ => return None,
            };
            players.push((player, name));
        }
        r.expect(&[11])?;
        r.0.is_empty().then_some(ReplayWrapper {
            battle_id,
            version,
            seat,
            map_id,
            creation_time,
            players,
        })
    }
}
