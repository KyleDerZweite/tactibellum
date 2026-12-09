use tb_domain::PatchData;
use tb_domain::live::LiveStarterPack;

const STARTER_PACK_COUNT: usize = 29;

#[derive(Debug)]
struct Draw {
    start: usize,
    end: usize,
    result: usize,
}

impl Draw {
    fn parse(line: &str) -> Option<Self> {
        let (start, draw) = line.strip_prefix("range from ")?.split_once(" to ")?;
        let (end, result) = draw.split_once(" rst ")?;
        Some(Self {
            start: start.parse().ok()?,
            end: end.parse().ok()?,
            result: result.parse().ok()?,
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct SpecialistDraft {
    pending: Option<(Draw, u8)>,
    draws: Vec<usize>,
    starter_draws: [Vec<Draw>; 8],
    invalid_starter_draws: bool,
    slots: [Option<usize>; 2],
    invalid: bool,
    closed: bool,
    prepared: bool,
}

impl SpecialistDraft {
    pub(super) fn observe_line(&mut self, line: &str) {
        if self.closed {
            if line == "[C] match prepare over , start advance team process" {
                self.prepared = true;
            }
            return;
        }
        if line.ends_with(" - [PushSelectAdvanceOver]") && line.contains(" recv message ") {
            self.closed = true;
            return;
        }
        if let Some((draw, remaining)) = self.pending.take() {
            if remaining > 1 {
                self.pending = Some((draw, remaining - 1));
            } else if line.starts_with("GameRiver.ReinforcementSystem:RandAdvance(") {
                self.record_draw(draw);
            }
        }
        if let Some(draw) = Draw::parse(line) {
            self.pending = Some((draw, 4));
        }
    }

    fn record_draw(&mut self, draw: Draw) {
        let step = self.draws.len();
        if !matches!(draw.end, 16 | 12) {
            if let Some(draws) = self.starter_draws.get_mut(step)
                && draws.len() < STARTER_PACK_COUNT
            {
                draws.push(draw);
            } else {
                self.invalid_starter_draws = true;
            }
            return;
        }
        let end = if step < 4 { 16 } else { 12 };
        let start = step % 4 + 1;
        if step >= 8
            || draw.end != end
            || draw.start != start
            || !(start..=end).contains(&draw.result)
        {
            self.invalid = true;
        } else {
            self.draws.push(draw.result - 1);
        }
    }

    pub(super) fn select(&mut self, player: u32, slot: usize) {
        if self.closed {
            return;
        }
        if let Some(previous) = self.slots.get_mut(player as usize)
            && slot < 4
            && previous.is_none_or(|previous| previous == slot)
        {
            *previous = Some(slot);
        } else {
            self.invalid = true;
        }
    }

    pub(super) fn confirmed(&self) -> Option<[Option<String>; 2]> {
        if !self.prepared || self.invalid || self.draws.len() != 8 {
            return None;
        }
        let mut pool: [u32; 16] = PatchData::bundled()
            .specialists
            .iter()
            .filter(|(_, entry)| entry.reactor_hp_modifier.is_some())
            .map(|(id, _)| id.parse().ok())
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        pool.sort_unstable();
        if pool.windows(2).any(|ids| ids[0] == ids[1]) {
            return None;
        }
        // The second player draws from the remaining specialists in ID order.
        for (index, &result) in self.draws[..4].iter().enumerate() {
            pool.swap(index, result);
        }
        let remaining = &mut pool[4..];
        remaining.sort_unstable();
        for (index, &result) in self.draws[4..].iter().enumerate() {
            remaining.swap(index, result);
        }
        Some([
            self.slots[0].map(|slot| pool[slot].to_string()),
            self.slots[1].map(|slot| pool[4 + slot].to_string()),
        ])
    }

    pub(super) fn confirmed_starter_packs(&self) -> [Option<LiveStarterPack>; 2] {
        let catalog = &PatchData::bundled().starter_packs;
        if self.invalid_starter_draws || catalog.len() != STARTER_PACK_COUNT {
            return [None, None];
        }
        let ids: Vec<_> = catalog.keys().copied().collect();
        let Some(ordered) = self.starter_offers(&ids, Vec::remove) else {
            return [None, None];
        };
        // A retry shrinks the range. Require ordered removal and swap removal
        // to agree on the selected pack because the log does not show pool order.
        let Some(unordered) = self.starter_offers(&ids, Vec::swap_remove) else {
            return [None, None];
        };
        std::array::from_fn(|player| {
            let slot = self.slots[player]?;
            let id = ordered[player][slot];
            (id == unordered[player][slot]).then(|| LiveStarterPack {
                id,
                pack: catalog[&id].clone(),
            })
        })
    }

    fn starter_offers(
        &self,
        ids: &[u32],
        remove: fn(&mut Vec<u32>, usize) -> u32,
    ) -> Option<[[u32; 4]; 2]> {
        let mut pool = ids.to_vec();
        let mut offers = [[0; 4]; 2];
        for (player, offer) in offers.iter_mut().enumerate() {
            for (slot, selected) in offer.iter_mut().enumerate() {
                let mut draws = self.starter_draws[player * 4 + slot].iter().peekable();
                draws.peek()?;
                while let Some(draw) = draws.next() {
                    if draw.start != slot + 1
                        || draw.end != pool.len()
                        || !(draw.start..=draw.end).contains(&draw.result)
                    {
                        return None;
                    }
                    let index = draw.result - 1;
                    if draws.peek().is_none() {
                        pool.swap(slot, index);
                        *selected = pool[slot];
                    } else {
                        remove(&mut pool, index);
                    }
                }
            }
            // The second player draws from the full pool minus the first offer.
            if player == 0 {
                pool = ids
                    .iter()
                    .copied()
                    .filter(|id| !offer.contains(id))
                    .collect();
            }
        }
        Some(offers)
    }
}
