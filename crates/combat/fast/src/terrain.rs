//! Fight-local terrain history. The caller supplies interactions in observation order.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EffectId(usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Oil,
    Fire,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Unknown,
    Unit(usize),
    Skill(usize),
    Terrain(EffectId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalReason {
    Expired,
    Cleared,
    Ignited,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removal {
    pub tick: u32,
    pub reason: RemovalReason,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effect {
    pub id: EffectId,
    pub kind: Kind,
    pub side: usize,
    pub position: (f64, f64),
    pub source: Source,
    /// Oil consumed to create this fire, distinct from the igniter.
    pub origin: Option<EffectId>,
    pub created_at: u32,
    pub removal: Option<Removal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Created(EffectId),
    Removed(EffectId, RemovalReason),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Terrain {
    tick: u32,
    // Append only. Indices remain valid after removal.
    effects: Vec<Effect>,
    events: Vec<Event>,
}

impl Terrain {
    /// Tick zero is available for pre-existing terrain.
    pub fn begin_tick(&mut self) {
        self.tick += 1;
        self.events.clear();
    }

    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Surviving effects in creation order.
    pub fn active(&self) -> impl Iterator<Item = &Effect> {
        self.effects.iter().filter(|e| e.removal.is_none())
    }

    pub fn get(&self, id: EffectId) -> Option<&Effect> {
        self.effects.get(id.0)
    }

    pub fn create(
        &mut self,
        kind: Kind,
        side: usize,
        position: (f64, f64),
        source: Source,
    ) -> EffectId {
        let id = EffectId(self.effects.len());
        self.effects.push(Effect {
            id,
            kind,
            side,
            position,
            source,
            origin: None,
            created_at: self.tick,
            removal: None,
        });
        self.events.push(Event::Created(id));
        id
    }

    pub fn remove(&mut self, id: EffectId, reason: RemovalReason) -> bool {
        let Some(effect) = self.effects.get_mut(id.0) else {
            return false;
        };
        if effect.removal.is_some() {
            return false;
        }
        effect.removal = Some(Removal {
            tick: self.tick,
            reason,
        });
        self.events.push(Event::Removed(id, reason));
        true
    }

    /// Consume live oil before recording the new fire. Invalid targets emit no events.
    pub fn ignite(&mut self, oil: EffectId, igniter: Source) -> Option<EffectId> {
        let patch = *self.get(oil)?;
        if patch.kind != Kind::Oil || !self.remove(oil, RemovalReason::Ignited) {
            return None;
        }
        let fire = self.create(Kind::Fire, patch.side, patch.position, igniter);
        self.effects[fire.0].origin = Some(oil);
        Some(fire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::{Created, Removed};
    use RemovalReason::{Cleared, Expired, Ignited};

    const POINT: (f64, f64) = (2.0, 3.0);

    #[test]
    fn same_tick_lifetime_survives_removal() {
        let mut terrain = Terrain::default();
        terrain.begin_tick();
        let id = terrain.create(Kind::Oil, 1, POINT, Source::Unknown);
        assert!(terrain.remove(id, Cleared));
        assert_eq!(terrain.events(), &[Created(id), Removed(id, Cleared)]);
        assert_eq!(terrain.active().count(), 0);
        assert_eq!(
            terrain.get(id),
            Some(&Effect {
                id,
                kind: Kind::Oil,
                side: 1,
                position: POINT,
                source: Source::Unknown,
                origin: None,
                created_at: 1,
                removal: Some(Removal {
                    tick: 1,
                    reason: Cleared,
                }),
            })
        );
    }

    #[test]
    fn identical_patches_have_independent_lifetimes() {
        let mut terrain = Terrain::default();
        let a = terrain.create(Kind::Oil, 0, POINT, Source::Unknown);
        let b = terrain.create(Kind::Oil, 0, POINT, Source::Unknown);
        assert_ne!(a, b);
        assert!(terrain.remove(a, Expired));
        assert!(!terrain.remove(a, Cleared));
        assert_eq!(
            terrain.events(),
            &[Created(a), Created(b), Removed(a, Expired)]
        );
        assert!(terrain.active().map(|e| e.id).eq([b]));
        terrain.begin_tick();
        assert!(terrain.events().is_empty());
        assert!(terrain.active().map(|e| e.id).eq([b]));
        assert_eq!(terrain.get(a).unwrap().removal.unwrap().reason, Expired);
    }

    #[test]
    fn ignition_chain_preserves_direct_sources_and_oil_ownership() {
        let mut terrain = Terrain::default();
        let a = terrain.create(Kind::Fire, 0, POINT, Source::Unit(4));
        let b = terrain.create(Kind::Oil, 1, POINT, Source::Unknown);
        let d = terrain.create(Kind::Oil, 0, (5.0, 6.0), Source::Skill(7));
        terrain.begin_tick();
        let c = terrain.ignite(b, Source::Terrain(a)).unwrap();
        assert_eq!(terrain.ignite(b, Source::Terrain(a)), None);
        assert_eq!(terrain.ignite(c, Source::Terrain(a)), None);
        assert_eq!(terrain.events(), &[Removed(b, Ignited), Created(c)]);
        terrain.begin_tick();
        let e = terrain.ignite(d, Source::Terrain(c)).unwrap();
        terrain.remove(a, Expired);
        terrain.remove(c, Cleared);
        assert!(terrain.active().map(|effect| effect.id).eq([e]));
        for (fire, oil, source, side) in [(e, d, c, 0), (c, b, a, 1)] {
            let effect = terrain.get(fire).unwrap();
            assert_eq!(effect.kind, Kind::Fire);
            assert_eq!(effect.source, Source::Terrain(source));
            assert_eq!(effect.origin, Some(oil));
            assert_eq!(effect.side, side);
            assert_eq!(effect.position, terrain.get(oil).unwrap().position);
            assert!(terrain.get(source).unwrap().removal.is_some());
        }
    }

    #[test]
    fn repeated_fights_preserve_ids_events_and_active_effects() {
        fn fight() -> Vec<(Vec<Event>, Vec<Effect>)> {
            let mut terrain = Terrain::default();
            let mut ticks = Vec::new();
            for source in [Source::Skill(8), Source::Unit(8)] {
                terrain.begin_tick();
                let id = terrain.create(Kind::Fire, 0, POINT, source);
                ticks.push((
                    terrain.events().to_vec(),
                    terrain.active().copied().collect(),
                ));
                assert_eq!(terrain.get(id).unwrap().source, source);
            }
            ticks
        }
        assert_eq!(fight(), fight());
    }
}
