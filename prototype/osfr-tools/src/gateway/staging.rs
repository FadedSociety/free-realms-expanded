use super::Gameplay;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

/// Several transaction layers can hold the same checkpoint. Only the first
/// writer needs its own gameplay state; a failed stage still drops its changes.
#[derive(Clone)]
pub(super) struct StagedGameplay(Arc<Gameplay>);

impl From<Gameplay> for StagedGameplay {
    fn from(game: Gameplay) -> Self { Self(Arc::new(game)) }
}

impl Deref for StagedGameplay {
    type Target = Gameplay;
    fn deref(&self) -> &Gameplay { &self.0 }
}

impl DerefMut for StagedGameplay {
    fn deref_mut(&mut self) -> &mut Gameplay { Arc::make_mut(&mut self.0) }
}
