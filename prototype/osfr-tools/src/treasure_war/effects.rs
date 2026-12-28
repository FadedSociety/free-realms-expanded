//! `CodeStringMappings.txt` Tcg_game_text_<art> and Tcg_traits_<art>, resolved
//! against the client locale. Only traits referenced by rules are needed. The
//! numbers are also the text ids shown by the movie. Scaled Dragon's 433408
//! is italic flavour text, not a rule. Salvager's scaling is in the card data.
use super::{Card, Color, Match, Ordering, Phase, Said, Side, Treasure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Plain = 0,
    Eagle = 433395,
    RoyalArcher = 433401,
    PitCrew = 433421,
    Sentry = 433430,
    Bruiser = 433436,
    Admiral = 433442,
    Digger = 433445,
    Garrison = 433451,
    Ninja = 433460,
    DiscardHand = 433466,
    TrollArcher = 433481,
    Pyrotechnician = 433496,
    Bixie = 433508,
    Shaman = 433514,
    Unicorn = 433520,
    Toad = 433529,
    Swap = 433535,
    Miner = 433541,
    Salvager = 433544,
    Guardian = 433553,
    Troublemaker = 433559,
    Banshee = 433589,
    Wizard = 433596,
    Bullseye = 433606,
    Mustang = 433678,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Trait {
    Animal,
    Pixie,
    Dwarf,
    Robgoblin,
    ForestTroll,
    Other,
}

impl Card {
    pub(super) fn effect(self) -> Effect {
        use Effect::*;
        match self.id {
            100020285 => Eagle,
            100020287 => RoyalArcher,
            100020293 => PitCrew,
            100020296 => Sentry,
            100020298 => Bruiser,
            100020300 => Admiral,
            100020301 => Digger,
            100020303 => Garrison,
            100020306 => Ninja,
            100020308 | 100021388 => DiscardHand,
            100020313 => TrollArcher,
            100020318 => Pyrotechnician,
            100020322 => Bixie,
            100020324 => Shaman,
            100020326 => Unicorn,
            100020329 => Toad,
            100020331 | 100021385 => Swap,
            100020333 => Miner,
            100020334 => Salvager,
            100020337 => Guardian,
            100020339 => Troublemaker,
            100020349 => Banshee,
            100020351 => Wizard,
            100020354 => Bullseye,
            100021386 => Mustang,
            _ => Plain,
        }
    }

    fn family(self) -> Trait {
        match self.id {
            100020285 | 100020288 | 100020292 | 100020294 | 100020308 | 100020310 | 100020329
            | 100020340 | 100020341 | 100020343 | 100020355 => Trait::Animal,
            100020287 | 100020300 | 100020303 | 100020316 | 100020327 | 100020331 | 100020335
            | 100020339 | 100020342 | 100020353 | 100020354 | 100020356 | 100021386 => Trait::Pixie,
            100020293 | 100020295 | 100020301 | 100020318 | 100020319 | 100020321 | 100020333
            | 100020334 => Trait::Dwarf,
            100020298 | 100020307 | 100020332 | 100020351 | 100021382 => Trait::Robgoblin,
            100020305 | 100020311 | 100020313 | 100020324 | 100020337 => Trait::ForestTroll,
            _ => Trait::Other,
        }
    }

    fn eligible(self, effect: Effect) -> bool {
        match effect {
            Effect::Eagle => self.family() == Trait::Animal,
            Effect::RoyalArcher => self.family() == Trait::Pixie,
            Effect::PitCrew => self.family() == Trait::Dwarf,
            Effect::Wizard => self.family() == Trait::Robgoblin,
            Effect::Swap => true,
            _ => false,
        }
    }

    pub(super) fn dueling(mut self, other: Card) -> Card {
        if self.effect() == Effect::Banshee && other.color == Color::Green && other.family() == Trait::Pixie {
            self.power = self.power.saturating_add(4);
        }
        self
    }

    pub(super) fn attacking(mut self, guardian: Card) -> (Card, Ordering) {
        let effect = self.effect();
        if effect == Effect::Bruiser && guardian.color == Color::Red {
            self.power = self.power.saturating_add(7);
        }
        let result = match guardian.effect() {
            Effect::Digger if effect != Effect::Plain => Ordering::Less,
            Effect::Toad if self.family() == Trait::Animal => Ordering::Less,
            _ if effect == Effect::Miner && self.color == guardian.color => guardian.power.cmp(&self.power),
            _ => self.duel(&guardian),
        };
        (self, result)
    }
}

impl Side {
    pub(super) fn boosted(&self, mut card: Card) -> Card {
        for source in &self.treasures {
            if source.taken || !source.up || source.card.id == card.id {
                continue;
            }
            let boosts = match source.card.effect() {
                Effect::Ninja => card.color == Color::Red,
                Effect::Shaman => card.family() == Trait::ForestTroll,
                _ => false,
            };
            if boosts {
                card.power = card.power.saturating_add(12);
            }
        }
        card
    }

    fn has_cost(&self, effect: Effect) -> bool {
        self.hand.iter().any(|card| card.eligible(effect))
    }

    fn discard_hand(&mut self) {
        self.discard.append(&mut self.hand);
    }

    // (R) Restore the first missing guardian, hidden again; no new draw or
    // reshuffle is printed on recovery cards. Keep the opponent's memory.
    fn recover(&mut self) {
        if let Some(card) = self.treasures.iter_mut().find(|t| t.taken) {
            card.taken = false;
            card.up = false;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Target,
    Discard,
    Swap,
    Replace(usize),
    Guard(usize),
    Steal,
}

impl Step {
    pub(super) fn actor(self, attacker: usize) -> usize {
        match self {
            Self::Guard(_) | Self::Steal => 1 - attacker,
            _ => attacker,
        }
    }
}

impl Match {
    // (R) With no target specified, expose a random still-hidden card, never
    // the current attack target. Neither player learns a face-down card early.
    fn expose(&mut self, owner: usize, except: Option<usize>) {
        let eligible = |(i, t): &(usize, &Treasure)| !t.taken && !t.up && except != Some(*i);
        let count = self.sides[owner].treasures.iter().enumerate().filter(eligible).count();
        if count != 0 {
            let picked = self.pick(count);
            let row = &mut self.sides[owner].treasures;
            if let Some((i, _)) = row.iter().enumerate().filter(eligible).nth(picked) {
                row[i].up = true;
                row[i].seen = true;
            }
        }
    }

    fn peek(&mut self, seat: usize, take: Option<Color>, out: &mut Vec<Said>) {
        let side = &mut self.sides[1 - seat];
        for (slot, t) in side.treasures.iter().enumerate() {
            if !t.taken {
                let token = side.in_play(t.card).token();
                out.push((seat, format!("TW_Peek\t{slot}\t{token}")));
            }
        }
        for t in &mut side.treasures {
            if !t.taken {
                t.seen = true;
                t.taken = take == Some(t.card.color);
            }
        }
    }

    pub(super) fn won_duel(&mut self, winner: usize, cards: [Card; 2], out: &mut Vec<Said>) {
        let loser = 1 - winner;
        if cards[loser].effect() == Effect::Bixie {
            self.expose(winner, None);
        }
        let effect = cards[winner].effect();
        let mut step = Step::Target;
        match effect {
            Effect::Sentry => self.sides[loser].discard_hand(),
            Effect::DiscardHand => self.sides[winner].discard_hand(),
            Effect::Pyrotechnician => {
                let row = &mut self.sides[winner].treasures;
                // Taken slots remain empty. Shuffle only the surviving guardians.
                let mut live = 0;
                for i in 0..row.len() {
                    if !row[i].taken {
                        row[i].up = false;
                        row[i].seen = false;
                        live += 1;
                        let n = (self.rng.next_u64() % live) as usize;
                        if let Some((j, _)) = row.iter().enumerate().filter(|(_, t)| !t.taken).nth(n) {
                            row.swap(i, j);
                        }
                    }
                }
            }
            Effect::Swap if !self.sides[winner].hand.is_empty() => step = Step::Swap,
            Effect::Wizard if self.sides[winner].lost() == 0 => (),
            Effect::Eagle | Effect::RoyalArcher | Effect::Wizard
                if self.sides[winner].has_cost(effect) => step = Step::Discard,
            _ => (),
        }
        self.prompt(winner, cards, step, out);
    }

    fn prompt(&mut self, attacker: usize, cards: [Card; 2], step: Step, out: &mut Vec<Said>) {
        self.phase = Phase::Attack { attacker, cards, step };
        for seat in [0, 1] {
            self.say_hand(out, seat);
            self.say_board(out, seat);
            self.say_duel(out, seat);
            self.say_phase(out, seat);
        }
    }

    /// Only send this mask to the acting seat: it discloses traits of cards in hand.
    fn eligible_slots(&self, seat: usize, step: Step, effect: Effect) -> impl Iterator<Item = bool> + '_ {
        let side = &self.sides[seat];
        let row = match step {
            Step::Replace(_) => &side.treasures[..],
            Step::Steal => &self.sides[1 - seat].treasures[..],
            _ => &[],
        };
        let hand = if row.is_empty() { &side.hand[..] } else { &[] };
        row.iter().map(|t| !t.taken).chain(hand.iter().map(move |c| c.eligible(effect)))
    }

    pub(super) fn pick_mask(&self, seat: usize, step: Step, effect: Effect) -> String {
        self.eligible_slots(seat, step, effect).map(|ok| if ok { 'y' } else { 'n' }).collect()
    }

    /// A printed cost or swap, never a substitute for a play or an attack.
    pub(crate) fn choose_effect(&mut self, seat: usize, slot: Option<usize>) -> Option<Vec<Said>> {
        let Phase::Attack { attacker, cards, step } = self.phase else { return None };
        if step == Step::Target || seat != step.actor(attacker) {
            return None;
        }
        let effect = step.effect(cards[attacker]);
        if let Some(index) = slot {
            if self.eligible_slots(seat, step, effect).nth(index) != Some(true) {
                return None;
            }
        } else if !matches!(step, Step::Discard | Step::Guard(_)) {
            return None;
        }
        let mut out = Vec::new();
        let side = &mut self.sides[seat];
        match step {
            Step::Target => return None,
            Step::Swap => self.prompt(attacker, cards, Step::Replace(slot?), &mut out),
            Step::Replace(hand) => {
                let t = &mut side.treasures[slot?];
                std::mem::swap(&mut t.card, &mut side.hand[hand]);
                t.up = false;
                t.seen = false;
                self.prompt(attacker, cards, Step::Target, &mut out);
            }
            Step::Steal => {
                self.sides[attacker].treasures[slot?].taken = true;
                self.after_attack(cards, &mut out);
            }
            Step::Discard | Step::Guard(_) => {
                if let Some(index) = slot {
                    side.discard.push(side.hand.remove(index));
                }
                if let Step::Guard(target) = step {
                    self.attack(attacker, cards, target, slot.is_some(), &mut out);
                } else {
                    if slot.is_some() {
                        match effect {
                            Effect::Eagle => {
                                for t in &mut self.sides[1 - seat].treasures {
                                    if !t.taken {
                                        t.up = true;
                                        t.seen = true;
                                    }
                                }
                            }
                            Effect::RoyalArcher => self.peek(seat, Some(Color::Green), &mut out),
                            Effect::Wizard => side.recover(),
                            _ => (),
                        }
                    }
                    if !self.finished(&mut out) {
                        self.prompt(attacker, cards, Step::Target, &mut out);
                    }
                }
            }
        }
        Some(out)
    }

    pub(super) fn computer_effect(&mut self, seat: usize, cards: [Card; 2], step: Step) -> Option<Vec<Said>> {
        let Phase::Attack { attacker, .. } = self.phase else { return None };
        let mut slot = self.eligible_slots(seat, step, step.effect(cards[attacker])).position(|ok| ok);
        if let Step::Guard(index) = step {
            let attack = self.sides[attacker].in_play(cards[attacker]);
            let guardian = self.sides[seat].in_play(self.sides[seat].treasures[index].card);
            let green = Card { color: Color::Green, ..guardian };
            if attack.attacking(green).1 >= attack.attacking(guardian).1 {
                slot = None;
            }
        }
        self.choose_effect(seat, slot)
    }

    pub(super) fn target(&mut self, attacker: usize, cards: [Card; 2], slot: usize) -> Vec<Said> {
        let mut out = Vec::new();
        let side = &self.sides[1 - attacker];
        if side.treasures[slot].card.effect() == Effect::PitCrew && side.has_cost(Effect::PitCrew) {
            self.prompt(attacker, cards, Step::Guard(slot), &mut out);
        } else {
            self.attack(attacker, cards, slot, false, &mut out);
        }
        out
    }

    fn attack(&mut self, attacker: usize, cards: [Card; 2], slot: usize, green: bool, out: &mut Vec<Said>) {
        let defender = 1 - attacker;
        let side = &self.sides[defender];
        let mut guardian = side.in_play(side.treasures[slot].card);
        if green {
            guardian.color = Color::Green;
        }
        let played = self.sides[attacker].in_play(cards[attacker]);
        let (card, result) = played.attacking(guardian);
        let taken = result == Ordering::Greater;
        for seat in [0, 1] {
            let theirs = u8::from(seat == attacker);
            if played != card {
                let token = card.token();
                let duel = if seat == attacker { format!("{token}\t-") } else { format!("-\t{token}") };
                out.push((seat, format!("TW_Duel\t{duel}\t0")));
            }
            out.push((seat, format!("TW_Flip\t{theirs}\t{slot}\t{}\t{}", guardian.token(), u8::from(taken))));
        }
        match (card.effect(), guardian.color) {
            (Effect::TrollArcher, Color::Red) => self.sides[attacker].recover(),
            (Effect::Garrison, Color::Green) | (Effect::Mustang, Color::Red) => self.expose(defender, Some(slot)),
            _ => (),
        }
        // Defending fires even on a loss. A recovery cannot restore the card
        // currently being contested, so apply it before marking that card taken.
        match guardian.effect() {
            Effect::Unicorn => self.sides[defender].recover(),
            Effect::Guardian => self.peek(defender, Some(Color::Red), out),
            Effect::Troublemaker => self.expose(attacker, None),
            _ => (),
        }
        let treasure = &mut self.sides[defender].treasures[slot];
        treasure.taken = taken;
        treasure.seen = true;
        if taken && card.effect() == Effect::Admiral {
            self.peek(attacker, None, out);
        } else if result == Ordering::Less {
            match guardian.effect() {
                Effect::Ninja | Effect::Shaman => treasure.up = true,
                Effect::Bullseye => return self.prompt(attacker, cards, Step::Steal, out),
                _ => (),
            }
        }
        self.after_attack(cards, out);
    }

    fn after_attack(&mut self, cards: [Card; 2], out: &mut Vec<Said>) {
        if !self.finished(out) {
            self.end_round(cards, out);
        }
    }

    fn finished(&mut self, out: &mut Vec<Said>) -> bool {
        let scores = [self.taken_by(0), self.taken_by(1)];
        if !scores.contains(&self.content.treasures) {
            return false;
        }
        // (R) Simultaneous last takes are level, like the round cap.
        self.phase = Phase::Over((scores[0] != scores[1]).then_some(usize::from(scores[1] > scores[0])));
        for seat in [0, 1] {
            self.say_board(out, seat);
            self.say_duel(out, seat);
            self.say_phase(out, seat);
        }
        true
    }
}

impl Step {
    pub(super) fn effect(self, winner: Card) -> Effect {
        match self {
            Self::Guard(_) => Effect::PitCrew,
            Self::Steal => Effect::Bullseye,
            _ => winner.effect(),
        }
    }
}
