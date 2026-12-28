//! Treasure War, MiniGameData 727 (the Games window row 1078): the rules, the cards and the
//! computer opponent. The table that runs them on the minigame lifecycle is
//! `crate::treasure_war_table`.
//!
//! Retail ran this game in a card client compiled into the exe, on card data its own server sent
//! at login; none of that data survives. This is a server-run stand-in: our rules, played through
//! a movie of our own on the shared Flash minigame channel (39/14 text both ways).
//!
//! The rules, from the game's own rules panel, the arena keeper's lines (client text 432006 and
//! 432008) and the Fandom page:
//! - Two players, each with a hand and face-down treasures. Both pick a card; the cards flip.
//!   Red beats green, green beats blue, blue beats red; the same colour goes to the higher power,
//!   and an equal power is a tie: both pick again.
//! - The duel's winner picks one of the loser's face-down treasures. It flips, and the winning
//!   card must beat it the same way. If it does the treasure is taken; if not it goes back face
//!   down, and the player has to remember it.
//! - Printed rules override the basic duel and attack. See `effects` for the client's text ids.
//! - Whoever takes every treasure of the other side wins.
//!
//! A tied duel ends the round; a tied attack leaves the treasure safe (JYoSoRzyLrI 238–240s,
//! 394–396s). The rules panel and a four-card hand are visible in u81ExQEeINs 188s and
//! JYoSoRzyLrI 192s. Reconstructed (R): the deck size, unfilmed colours and powers, discard and
//! replacement, reshuffling when the deck runs out, the round cap and the opponents' skill.
//! Client text 432006 names the colour wheel the other way round; the rules panel and a filmed
//! duel (blue 6 beating red 4) agree with each other, so they win.
mod effects;
use effects::Step;
use crate::power_ups::Rng;
use serde::Deserialize;
use std::{
    cmp::Ordering,
    collections::BTreeSet,
    fs,
    io::{self, Read},
    path::Path,
    sync::Arc,
};

pub const CONTENT_FILE: &str = "treasure_war.json";
const MAX_CONTENT: u64 = 256 * 1024;
const MAX_CARDS: usize = 512;
const MAX_OPPONENTS: usize = 256;
const MAX_POWER: u8 = 12;
const MAX_SIDE: usize = 8;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Red,
    Green,
    Blue,
}

impl Color {
    fn beats(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Red, Self::Green) | (Self::Green, Self::Blue) | (Self::Blue, Self::Red)
        )
    }

    /// The movie's colour number.
    fn code(self) -> u8 {
        self as u8
    }
}

/// Where a card's colour and power come from; never gameplay input.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Evidence {
    #[serde(rename = "frame")]
    Frame,
    R,
}

/// One card: its art id (`<id>.dds`), its title's text id, and what decides a duel.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Card {
    pub id: u32,
    pub name_id: u32,
    pub color: Color,
    pub power: u8,
    /// Added in play for each treasure the opponent has taken from this card's owner.
    #[serde(default)]
    pub power_per_lost_treasure: u8,
    pub evidence: Evidence,
}

impl Card {
    /// `Greater` when this card beats `other`.
    pub fn duel(&self, other: &Self) -> Ordering {
        if self.color.beats(other.color) {
            Ordering::Greater
        } else if other.color.beats(self.color) {
            Ordering::Less
        } else {
            self.power.cmp(&other.power)
        }
    }

    fn token(&self) -> String {
        format!(
            "{},{},{},{}",
            self.id,
            self.name_id,
            self.color.code(),
            self.power
        )
    }
}

/// A computer opponent: its name's text id and its `campaignImage_<image>.dds` picture.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Opponent {
    pub name_id: u32,
    pub image: u32,
    /// (R) 0 plays at random, 1 plays its strongest card and remembers treasures, 2 plays the
    /// card that beats the most of the set.
    pub skill: u8,
}

/// The arena keeper who offers the game in the world (`npc_spawns_extra.json`).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Arena {
    pub npc: u64,
    pub name: String,
    pub position: [f32; 3],
}

/// The client's own lines for each state of the game.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Prompts {
    pub choose: u32,
    pub opponent_choosing: u32,
    pub attack: u32,
    pub opponent_attacking: u32,
    pub waiting: u32,
    pub won: u32,
    pub lost: u32,
}

/// `treasure_war.json`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Content {
    pub schema_version: u32,
    /// Provenance note; never gameplay input.
    #[serde(default)]
    pub source: Option<String>,
    /// Whether players can start the game. The movie is our own, so the row stays closed until
    /// the file reaches players.
    pub open: bool,
    pub game_id: i32,
    pub name_id: i32,
    pub description_id: i32,
    pub icon_id: i32,
    pub movie: String,
    pub preload_file: String,
    pub hand_size: usize,
    pub treasures: usize,
    pub deck_size: usize,
    pub max_rounds: u32,
    pub win_coins: u32,
    pub goal_name_id: u32,
    pub goal_description_id: u32,
    pub arena: Arena,
    pub prompts: Prompts,
    pub cards: Vec<Card>,
    pub opponents: Vec<Opponent>,
}

impl Content {
    pub fn load(directory: &Path) -> io::Result<Self> {
        let mut text = String::new();
        fs::File::open(directory.join(CONTENT_FILE))?
            .take(MAX_CONTENT + 1)
            .read_to_string(&mut text)?;
        if text.len() as u64 > MAX_CONTENT {
            return Err(invalid("treasure war content too large"));
        }
        let content: Self = serde_json::from_str(&text).map_err(invalid)?;
        content.validate()?;
        Ok(content)
    }

    pub fn validate(&self) -> io::Result<()> {
        let sides = [self.hand_size, self.treasures];
        if self.schema_version != 1
            || self.game_id <= 0
            || self.name_id <= 0
            || self.description_id <= 0
            || self.icon_id <= 0
            || self.goal_name_id == 0
            || sides.iter().any(|size| !(1..=MAX_SIDE).contains(size))
            // One card to spare, so a hand can always be refilled.
            || self.deck_size <= self.hand_size + self.treasures
            || self.deck_size > self.cards.len()
            || self.cards.len() > MAX_CARDS
            || !(1..=1000).contains(&self.max_rounds)
            || self.win_coins > 1000
            || self.opponents.is_empty()
            || self.opponents.len() > MAX_OPPONENTS
            || self.arena.npc == 0
            || self.arena.name.is_empty()
        {
            return Err(invalid("invalid treasure war content"));
        }
        let mut seen = BTreeSet::new();
        for card in &self.cards {
            // The final lost treasure ends play. Every earlier power must fit a card token.
            let peak = u16::from(card.power)
                + u16::from(card.power_per_lost_treasure) * (self.treasures - 1) as u16;
            if card.id == 0
                || card.name_id == 0
                || card.power > MAX_POWER
                || peak > u16::from(u8::MAX)
                || !seen.insert(card.id)
            {
                return Err(invalid("invalid treasure war card"));
            }
        }
        if self
            .opponents
            .iter()
            .any(|row| row.name_id == 0 || row.skill > 2)
        {
            return Err(invalid("invalid treasure war opponent"));
        }
        Ok(())
    }
}

/// What a seat may be asked to do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Each seat's pick, face down until both are in.
    Choose([Option<Card>; 2]),
    /// The winner picks a treasure. Keep both base cards for the discard.
    Attack { attacker: usize, cards: [Card; 2], step: Step },
    /// `None` when the round cap ended it level.
    Over(Option<usize>),
}

#[derive(Clone, Copy, Debug)]
struct Treasure {
    card: Card,
    taken: bool,
    /// An opponent may remember a peek even once the card is hidden.
    seen: bool,
    up: bool,
}

#[derive(Clone, Debug)]
struct Side {
    deck: Vec<Card>,
    hand: Vec<Card>,
    discard: Vec<Card>,
    treasures: Vec<Treasure>,
}

impl Side {
    fn lost(&self) -> usize {
        self.treasures.iter().filter(|treasure| treasure.taken).count()
    }

    // Keep the printed value in the hand, deck, discard and treasure row. The same card
    // can come back later, when its owner has lost more treasures.
    fn in_play(&self, mut card: Card) -> Card {
        if card.power_per_lost_treasure != 0 {
            let bonus = card.power_per_lost_treasure.saturating_mul(self.lost() as u8);
            card.power = card.power.saturating_add(bonus);
        }
        self.boosted(card)
    }
}

/// One seat's message, for whoever sits there.
pub type Said = (usize, String);

/// One game between seats 0 and 1. Each seat is told only what it may see: its own hand, both
/// cards of a finished duel, and a treasure when it flips.
#[derive(Clone, Debug)]
pub struct Match {
    content: Arc<Content>,
    sides: [Side; 2],
    phase: Phase,
    round: u32,
    rng: Rng,
}

impl Match {
    /// Deals both seats a shuffled deck from the whole set (R: everyone owns every card).
    pub fn new(content: Arc<Content>, mut rng: Rng) -> Self {
        let mut deal = || {
            let mut deck = content.cards.clone();
            shuffle(&mut deck, &mut rng);
            deck.truncate(content.deck_size);
            let mut take = |count: usize| deck.split_off(deck.len().saturating_sub(count));
            let treasures = take(content.treasures);
            let hand = take(content.hand_size);
            Side {
                deck,
                hand,
                discard: Vec::new(),
                treasures: (treasures.into_iter())
                    .map(|card| Treasure {
                        card,
                        taken: false,
                        seen: false,
                        up: false,
                    })
                    .collect(),
            }
        };
        let sides = [deal(), deal()];
        Self {
            content,
            sides,
            phase: Phase::Choose([None; 2]),
            round: 0,
            rng,
        }
    }

    /// The winner's seat once the game is over; `Some(None)` is a level game, nobody's win.
    pub fn result(&self) -> Option<Option<usize>> {
        match self.phase {
            Phase::Over(winner) => Some(winner),
            _ => None,
        }
    }

    /// Which seats the game waits on. Both, while neither has picked: then neither is the one
    /// holding the game up.
    pub fn waiting(&self) -> [bool; 2] {
        match self.phase {
            Phase::Choose(picks) => picks.map(|pick| pick.is_none()),
            Phase::Attack { attacker, step, .. } => {
                let actor = step.actor(attacker);
                [actor == 0, actor == 1]
            }
            Phase::Over(_) => [false; 2],
        }
    }

    /// A seat the game waits on, lowest first.
    pub fn waiting_on(&self) -> Option<usize> {
        self.waiting().iter().position(|waited| *waited)
    }

    /// Treasures `seat` has taken.
    pub fn taken_by(&self, seat: usize) -> usize {
        self.sides[1 - seat % 2].lost()
    }

    /// Everything `seat` may see, enough for its movie to draw the table from nothing.
    pub fn snapshot(&self, seat: usize) -> Vec<Said> {
        let mut out = Vec::new();
        self.say_hand(&mut out, seat);
        self.say_board(&mut out, seat);
        self.say_duel(&mut out, seat);
        self.say_phase(&mut out, seat);
        out
    }

    /// `seat` plays the card in hand slot `slot`. `None` when that is not theirs to do now.
    pub fn play(&mut self, seat: usize, slot: usize) -> Option<Vec<Said>> {
        let Phase::Choose(mut picks) = self.phase else {
            return None;
        };
        if seat > 1 || picks[seat].is_some() || slot >= self.sides[seat].hand.len() {
            return None;
        }
        picks[seat] = Some(self.sides[seat].hand.remove(slot));
        self.phase = Phase::Choose(picks);
        let mut out = Vec::new();
        self.say_hand(&mut out, seat);
        let [Some(first), Some(second)] = picks else {
            for to in [0, 1] {
                self.say_duel(&mut out, to);
                self.say_phase(&mut out, to);
            }
            return Some(out);
        };
        let cards = [first, second];
        let first = self.sides[0].in_play(first).dueling(second);
        let second = self.sides[1].in_play(second).dueling(first);
        let (left, right) = match first.duel(&second) {
            Ordering::Equal => (3, 3),
            Ordering::Greater => (1, 2),
            Ordering::Less => (2, 1),
        };
        out.push((0, duel_text(first, second, left)));
        out.push((1, duel_text(second, first, right)));
        if left == 3 {
            self.end_round(cards, &mut out);
        } else {
            self.won_duel(usize::from(right == 1), cards, &mut out);
        }
        Some(out)
    }

    /// The duel's winner attacks treasure `slot` of the other seat. `None` when that is not
    /// theirs to do now.
    pub fn take(&mut self, seat: usize, slot: usize) -> Option<Vec<Said>> {
        let Phase::Attack { attacker, cards, step: Step::Target } = self.phase else {
            return None;
        };
        if seat != attacker || self.sides[1 - attacker].treasures.get(slot)?.taken {
            return None;
        }
        Some(self.target(attacker, cards, slot))
    }

    /// Both played cards are discarded and replaced (R), and the next round opens, unless the
    /// cap ends the game on treasures taken.
    fn end_round(&mut self, cards: [Card; 2], out: &mut Vec<Said>) {
        let hand_size = self.content.hand_size;
        for (side, card) in self.sides.iter_mut().zip(cards) {
            side.discard.push(card);
            while side.hand.len() < hand_size {
                if side.deck.is_empty() {
                    shuffle(&mut side.discard, &mut self.rng);
                    side.deck.append(&mut side.discard);
                }
                let Some(card) = side.deck.pop() else { break };
                side.hand.push(card);
            }
        }
        self.round += 1;
        self.phase = if self.round >= self.content.max_rounds {
            Phase::Over(match self.taken_by(0).cmp(&self.taken_by(1)) {
                Ordering::Greater => Some(0),
                Ordering::Less => Some(1),
                Ordering::Equal => None,
            })
        } else {
            Phase::Choose([None; 2])
        };
        for to in [0, 1] {
            self.say_hand(out, to);
            self.say_board(out, to);
            self.say_duel(out, to);
            self.say_phase(out, to);
        }
    }

    fn say_hand(&self, out: &mut Vec<Said>, seat: usize) {
        use std::fmt::Write;
        let side = &self.sides[seat];
        let mut hand = String::from("TW_Hand");
        for card in &side.hand {
            let visible = side.in_play(*card);
            let _ = write!(hand, "\t{},{}", visible.token(), card.effect() as u32);
        }
        out.push((seat, hand));
    }

    /// Each side's treasures, the seat's own first: `d` face down, `t` taken.
    fn say_board(&self, out: &mut Vec<Said>, seat: usize) {
        let row = |side: &Side| -> String {
            let slots = side.treasures.iter();
            slots
                .map(|treasure| if treasure.taken { 't' } else { 'd' })
                .collect()
        };
        let (mine, theirs) = (row(&self.sides[seat]), row(&self.sides[1 - seat]));
        out.push((seat, format!("TW_Board\t{mine}\t{theirs}")));
        for owner in [seat, 1 - seat] {
            let side = &self.sides[owner];
            for (slot, t) in side.treasures.iter().enumerate() {
                // The defender deciding whether to pay Pit Crew's cost must
                // see which guardian would change colour before choosing.
                let defending = owner == seat && matches!(self.phase,
                    Phase::Attack { attacker, step: Step::Guard(index), .. }
                        if seat != attacker && slot == index);
                if (t.up || defending) && !t.taken {
                    let token = side.in_play(t.card).token();
                    let theirs = u8::from(owner != seat);
                    out.push((seat, format!("TW_Face\t{theirs}\t{slot}\t{token}")));
                }
            }
        }
    }

    /// Both picks stay face down until the reveal (Uq1xKk0lLII 34–36s).
    fn say_duel(&self, out: &mut Vec<Said>, seat: usize) {
        let text = match self.phase {
            Phase::Choose(picks) => {
                let backs = picks.map(|pick| if pick.is_some() { "?" } else { "-" });
                format!("TW_Duel\t{}\t{}\t0", backs[seat], backs[1 - seat])
            }
            Phase::Attack { attacker, cards, .. } => {
                let winner = self.sides[attacker].in_play(cards[attacker]).token();
                if attacker == seat {
                    format!("TW_Duel\t{winner}\t-\t0")
                } else {
                    format!("TW_Duel\t-\t{winner}\t0")
                }
            }
            Phase::Over(_) => "TW_Duel\t-\t-\t0".into(),
        };
        out.push((seat, text));
    }

    fn say_phase(&self, out: &mut Vec<Said>, seat: usize) {
        let prompts = &self.content.prompts;
        let (name, text_id) = match self.phase {
            Phase::Choose(picks) if picks[seat].is_none() => ("choose", prompts.choose),
            Phase::Choose(_) => ("wait", prompts.opponent_choosing),
            Phase::Attack { attacker, cards, step } if step != Step::Target && step.actor(attacker) == seat => {
                let (name, prompt) = match step {
                    Step::Swap => ("swap", 433298),
                    Step::Replace(_) => ("replace", 433301),
                    Step::Steal => ("steal", 433302),
                    _ => ("discard", 433298),
                };
                let effect = step.effect(cards[attacker]);
                let mask = self.pick_mask(seat, step, effect);
                let (mine, theirs) = (self.taken_by(seat), self.taken_by(1 - seat));
                out.push((seat, format!(
                    "TW_Phase\t{name}\t{prompt}\t{mine}\t{theirs}\t{mask}\t{}", effect as u32
                )));
                return;
            }
            Phase::Attack { attacker, step: Step::Target, .. } if attacker == seat => ("attack", prompts.attack),
            Phase::Attack { step: Step::Guard(_) | Step::Discard | Step::Swap, .. } =>
                ("wait", prompts.opponent_choosing),
            Phase::Attack { .. } => ("defend", prompts.opponent_attacking),
            Phase::Over(Some(winner)) if winner == seat => ("won", prompts.won),
            Phase::Over(_) => ("lost", prompts.lost),
        };
        let score = format!("{}\t{}", self.taken_by(seat), self.taken_by(1 - seat));
        out.push((seat, format!("TW_Phase\t{name}\t{text_id}\t{score}")));
    }

    /// The computer's moves for `seat` in this round. It reads nothing a player in that
    /// seat could not see, and does not pre-play the next round's card.
    pub fn play_computer(&mut self, seat: usize, skill: u8) -> Vec<Said> {
        let mut out = Vec::new();
        loop {
            let said = match self.phase {
                Phase::Choose(picks) if out.is_empty() && picks.get(seat) == Some(&None) => {
                    let slot = self.computer_card(seat, skill);
                    self.play(seat, slot)
                }
                Phase::Attack { attacker, cards, step: Step::Target } if attacker == seat => {
                    let slot = self.computer_treasure(seat, skill, cards[seat]);
                    self.take(seat, slot)
                }
                Phase::Attack { attacker, cards, step } if step.actor(attacker) == seat =>
                    self.computer_effect(seat, cards, step),
                _ => None,
            };
            match said {
                Some(said) => out.extend(said),
                None => return out,
            }
        }
    }

    fn pick(&mut self, count: usize) -> usize {
        // `count` is a hand or a treasure row, never 0 where this is called.
        (self.rng.next_u64() % count.max(1) as u64) as usize
    }

    fn computer_card(&mut self, seat: usize, skill: u8) -> usize {
        let side = &self.sides[seat];
        let hand = &side.hand;
        let beaten = |card: Card| {
            self.content.cards.iter().filter(|other| {
                let other = self.sides[1 - seat].in_play(**other);
                card.dueling(other).duel(&other.dueling(card)) == Ordering::Greater
            }).count()
        };
        let best = match skill {
            0 => None,
            1 => (0..hand.len()).max_by_key(|slot| side.in_play(hand[*slot]).power),
            _ => (0..hand.len()).max_by_key(|slot| beaten(side.in_play(hand[*slot]))),
        };
        let count = hand.len();
        best.unwrap_or_else(|| self.pick(count))
    }

    fn computer_treasure(&mut self, seat: usize, skill: u8, card: Card) -> usize {
        let card = self.sides[seat].in_play(card);
        let theirs = &self.sides[1 - seat];
        let open = |keep: &dyn Fn(&Treasure) -> bool| -> Vec<usize> {
            let slots = theirs.treasures.iter().enumerate();
            slots
                .filter(|(_, treasure)| !treasure.taken && keep(treasure))
                .map(|(slot, _)| slot)
                .collect()
        };
        let beats = |treasure: &Treasure| {
            card.attacking(theirs.in_play(treasure.card)).1 == Ordering::Greater
        };
        // A remembered treasure it can beat, else one it has not seen, else any.
        let mut choices = Vec::new();
        if skill > 0 {
            choices = open(&|treasure| treasure.seen && beats(treasure));
            if choices.is_empty() {
                choices = open(&|treasure| !treasure.seen);
            }
        }
        if choices.is_empty() {
            choices = open(&|_| true);
        }
        let at = self.pick(choices.len());
        choices.get(at).copied().unwrap_or(0)
    }
}

fn duel_text(mine: Card, theirs: Card, outcome: u8) -> String {
    format!("TW_Duel\t{}\t{}\t{outcome}", mine.token(), theirs.token())
}

fn shuffle(cards: &mut [Card], rng: &mut Rng) {
    for last in (1..cards.len()).rev() {
        cards.swap(last, (rng.next_u64() % (last as u64 + 1)) as usize);
    }
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(crate) fn content() -> Arc<Content> {
        let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/content");
        Arc::new(Content::load(&folder).unwrap())
    }

    fn card(color: Color, power: u8) -> Card {
        Card {
            id: 1,
            name_id: 1,
            color,
            power,
            power_per_lost_treasure: 0,
            evidence: Evidence::R,
        }
    }

    fn texts(said: &[Said], seat: usize) -> Vec<&str> {
        said.iter()
            .filter(|(to, _)| *to == seat)
            .map(|(_, text)| text.as_str())
            .collect()
    }

    /// A game where seat 0 holds only `mine` and seat 1 only `theirs`, treasures included.
    fn rigged(mine: Card, theirs: Card) -> Match {
        let mut game = Match::new(content(), Rng::seeded(7));
        for (side, card) in game.sides.iter_mut().zip([mine, theirs]) {
            side.hand.fill(card);
            side.deck.fill(card);
            side.treasures
                .iter_mut()
                .for_each(|treasure| treasure.card = card);
        }
        game
    }

    #[test]
    fn the_shipped_content_loads_closed_and_deals_a_whole_table() {
        let content = content();
        assert!(
            !content.open,
            "the movie has not shipped: the row stays closed"
        );
        assert_eq!((content.hand_size, content.treasures), (4, 4));
        for color in [Color::Red, Color::Green, Color::Blue] {
            assert!(content.cards.iter().any(|card| card.color == color));
        }
        let game = Match::new(content.clone(), Rng::seeded(1));
        for side in &game.sides {
            assert_eq!((side.hand.len(), side.treasures.len()), (4, 4));
            assert_eq!(side.deck.len(), content.deck_size - 8);
        }
    }

    #[test]
    fn the_colour_wheel_then_power_then_a_tie() {
        use Color::*;
        // The filmed duel: Robgoblin Wizard, blue 6, beat Scaled Dragon, red 4.
        assert_eq!(card(Blue, 6).duel(&card(Red, 4)), Ordering::Greater);
        assert_eq!(card(Red, 0).duel(&card(Green, 12)), Ordering::Greater);
        assert_eq!(card(Green, 0).duel(&card(Blue, 12)), Ordering::Greater);
        assert_eq!(card(Green, 12).duel(&card(Red, 0)), Ordering::Less);
        assert_eq!(card(Red, 7).duel(&card(Red, 4)), Ordering::Greater);
        assert_eq!(card(Red, 4).duel(&card(Red, 4)), Ordering::Equal);
    }

    #[test]
    fn a_pick_stays_hidden_until_both_are_in() {
        let mut game = rigged(card(Color::Blue, 6), card(Color::Red, 4));
        let said = game.play(0, 0).unwrap();
        assert!(texts(&said, 0).contains(&"TW_Duel\t?\t-\t0"));
        assert!(texts(&said, 1).contains(&"TW_Duel\t-\t?\t0"), "{said:?}");
        assert!(
            texts(&said, 1).iter().all(|text| !text.contains(",2,6")),
            "the card leaked"
        );
        assert!(game.play(0, 0).is_none(), "one card a round");
        assert_eq!(game.waiting_on(), Some(1));
        let said = game.play(1, 0).unwrap();
        assert!(texts(&said, 0).contains(&"TW_Duel\t1,1,2,6\t1,1,0,4\t1"));
        assert!(texts(&said, 1).contains(&"TW_Duel\t1,1,0,4\t1,1,2,6\t2"));
        assert!(texts(&said, 0).contains(&"TW_Duel\t1,1,2,6\t-\t0"));
        assert!(texts(&game.snapshot(1), 1).contains(&"TW_Duel\t-\t1,1,2,6\t0"));
        assert!(
            texts(&said, 0)
                .iter()
                .any(|text| text.starts_with("TW_Phase\tattack\t433303"))
        );
        assert!(
            texts(&said, 1)
                .iter()
                .any(|text| text.starts_with("TW_Phase\tdefend\t433299"))
        );
    }

    #[test]
    fn salvager_counts_its_owners_losses_in_the_duel_attack_and_defense() {
        // JYoSoRzyLrI 492–510s: G2 becomes G11 against Weaponsmith G6 after three
        // losses. u81ExQEeINs 484s: it also defends as G11 in the last treasure slot.
        let cards = content();
        let find = |id| *cards.cards.iter().find(|card| card.id == id).unwrap();
        let salvager = find(100020334);
        let smith = find(100020309);
        for owner in [0, 1] {
            let mut game = rigged(smith, smith);
            let side = &mut game.sides[owner];
            side.hand[0] = salvager;
            for treasure in &mut side.treasures[..3] {
                treasure.taken = true;
            }
            assert_eq!(game.computer_card(owner, 1), 0);
            game.play(0, 0).unwrap();
            let duel = game.play(1, 0).unwrap();
            assert!(texts(&duel, owner).contains(
                &"TW_Duel\t100020334,433543,1,11\t100020309,433468,1,6\t1"
            ));
            assert!(game.take(owner, 0).is_some());
            assert_eq!(game.taken_by(owner), 1);

            // The opponent wins the next duel, but cannot beat the last guardian.
            game.sides[owner].hand[0] = card(Color::Blue, 1);
            game.sides[owner].treasures[3].card = salvager;
            game.play(owner, 0).unwrap();
            game.play(1 - owner, 0).unwrap();
            let flip = game.take(1 - owner, 3).unwrap();
            assert!(texts(&flip, owner).contains(&"TW_Flip\t0\t3\t100020334,433543,1,11\t0"));
            assert_eq!(game.result(), None);
            assert_eq!(game.taken_by(1 - owner), 3);
        }
    }

    fn printed(id: u32) -> Card {
        *content().cards.iter().find(|card| card.id == id).unwrap()
    }

    #[test]
    fn royal_archer_cost_is_private_and_can_win_before_an_attack() {
        let mut game = rigged(card(Color::Red, 1), card(Color::Green, 5));
        game.sides[0].hand[0] = printed(100020287);
        game.sides[0].hand[2] = printed(100020331);
        game.play(0, 0).unwrap();
        let duel = game.play(1, 0).unwrap();
        assert!(texts(&duel, 0).iter().any(|s| s.ends_with("\tnyn\t433401")));
        assert!(!texts(&duel, 1).iter().any(|s| s.contains("nyn")));
        assert!(game.choose_effect(1, Some(1)).is_none());
        assert!(game.choose_effect(0, Some(0)).is_none());
        assert!(game.take(0, 0).is_none());
        let mut pass = game.clone();
        pass.choose_effect(0, None).unwrap();
        assert_eq!(pass.taken_by(0), 0);
        assert!(pass.take(0, 0).is_some());

        let said = game.choose_effect(0, Some(1)).unwrap();
        assert_eq!(texts(&said, 0).iter().filter(|s| s.starts_with("TW_Peek\t")).count(), 4);
        assert!(!texts(&said, 1).iter().any(|s| s.starts_with("TW_Peek\t")));
        assert_eq!(game.result(), Some(Some(0)));
        assert!(game.choose_effect(0, Some(1)).is_none());
        assert!(game.take(0, 0).is_none());
    }

    #[test]
    fn a_defenders_optional_dwarf_can_save_a_treasure() {
        let mut game = rigged(card(Color::Blue, 9), card(Color::Red, 1));
        game.sides[1].treasures[0].card = printed(100020293);
        game.sides[1].hand[1] = printed(100020301);
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let pending = game.take(0, 0).unwrap();
        assert_eq!(game.waiting(), [false, true]);
        assert!(texts(&pending, 1).iter().any(|s| s.starts_with("TW_Face\t0\t0\t100020293,")));
        assert!(!texts(&pending, 0).iter().any(|s| s.starts_with("TW_Face\t")));
        let mut pass = game.clone();
        pass.choose_effect(1, None).unwrap();
        assert_eq!(pass.taken_by(0), 1);
        let defended = game.play_computer(1, 2);
        assert!(texts(&defended, 0).contains(&"TW_Flip\t1\t0\t100020293,395757,1,8\t0"));
        assert_eq!(game.taken_by(0), 0);
        assert_eq!(game.sides[1].hand.len(), 4);
        assert_eq!(game.waiting(), [true, true]);
    }

    #[test]
    fn swapping_neither_leaks_the_replacement_nor_restores_a_taken_slot() {
        let mut game = rigged(card(Color::Blue, 9), card(Color::Red, 1));
        game.sides[0].hand[0] = printed(100020331);
        game.sides[0].hand[1] = printed(100020301);
        game.sides[0].treasures[0].taken = true;
        game.sides[0].treasures[1].up = true;
        game.sides[0].treasures[1].seen = true;
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        assert!(game.choose_effect(0, None).is_none());
        game.choose_effect(0, Some(0)).unwrap();
        assert!(game.choose_effect(0, Some(0)).is_none());
        let said = game.choose_effect(0, Some(1)).unwrap();
        let replacement = game.sides[0].treasures[1];
        assert_eq!(replacement.card.id, 100020301);
        assert!(!replacement.seen && !replacement.up);
        assert!(!texts(&said, 1).iter().any(|s| s.contains("100020301")));
        assert!(game.take(0, 0).is_some());
    }

    #[test]
    fn a_guardian_can_end_the_game_for_the_defender() {
        let mut game = rigged(card(Color::Red, 1), card(Color::Green, 5));
        game.sides[1].treasures[0].card = printed(100020337);
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        game.take(0, 0).unwrap();
        assert_eq!(game.result(), Some(Some(1)));
        assert_eq!(game.taken_by(1), 4);
        assert_eq!(game.taken_by(0), 0);
    }

    #[test]
    fn bullseye_chooses_an_untaken_opposing_treasure_without_a_second_duel() {
        let mut game = rigged(card(Color::Blue, 2), card(Color::Red, 1));
        game.sides[1].treasures[0].card = printed(100020354);
        game.sides[0].treasures[0].taken = true;
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        game.take(0, 0).unwrap();
        assert_eq!(game.waiting(), [false, true]);
        assert!(game.choose_effect(1, Some(0)).is_none());
        game.choose_effect(1, Some(2)).unwrap();
        assert!(game.sides[0].treasures[2].taken);
        assert_eq!(game.taken_by(1), 2);
        assert_eq!(game.waiting(), [true, true]);
    }

    #[test]
    fn treasure_protection_inversion_and_colour_bonuses_are_contextual() {
        use Color::*;
        let plain = card(Blue, 1);
        let miner = Card { color: Blue, power: 1, ..printed(100020333) };
        assert_eq!(miner.attacking(card(Blue, 8)).1, Ordering::Greater);
        assert_eq!(miner.attacking(card(Green, 8)).1, Ordering::Less);
        let digger = printed(100020301);
        assert_eq!(plain.attacking(digger).1, Ordering::Greater);
        assert_eq!(miner.attacking(digger).1, Ordering::Less);
        let animal = Card { id: 100020288, ..plain };
        assert_eq!(animal.attacking(printed(100020329)).1, Ordering::Less);
        let bruiser = printed(100020298);
        assert_eq!(bruiser.attacking(card(Red, 8)).1, Ordering::Greater);
        assert_eq!(bruiser.duel(&card(Red, 8)), Ordering::Less);
        let banshee = printed(100020349);
        let pixie = Card { id: 100020287, ..card(Green, 1) };
        assert_eq!(banshee.dueling(pixie).power, banshee.power + 4);
        assert_eq!(banshee.dueling(card(Green, 1)), banshee);
    }

    #[test]
    fn only_a_face_up_aura_boosts_the_next_round_and_not_itself() {
        let mut game = rigged(card(Color::Blue, 2), card(Color::Red, 1));
        let ninja = printed(100020306);
        game.sides[1].treasures[1].card = ninja;
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let said = game.take(0, 1).unwrap();
        assert!(texts(&said, 0).iter().any(|s| s.starts_with("TW_Face\t1\t1\t100020306,")));
        let side = &game.sides[1];
        assert_eq!(side.in_play(side.hand[0]).power, 13);
        assert_eq!(side.in_play(ninja), ninja);
        game.sides[1].treasures[1].taken = true;
        assert_eq!(game.sides[1].in_play(card(Color::Red, 1)).power, 1);
    }

    #[test]
    fn sentry_and_discarding_winners_empty_only_the_named_hand_then_refill() {
        for (id, empty) in [(100020296, 1), (100020308, 0), (100021388, 0)] {
            let mut game = rigged(card(Color::Red, 1), card(Color::Green, 2));
            game.sides[0].hand[0].id = id;
            game.play(0, 0).unwrap();
            game.play(1, 0).unwrap();
            assert!(game.sides[empty].hand.is_empty());
            assert_eq!(game.sides[1 - empty].hand.len(), 3);
            game.take(0, 0).unwrap();
            assert!(game.sides.iter().all(|s| s.hand.len() == 4));
        }
    }

    #[test]
    fn turning_guardians_back_down_erases_remembered_positions_and_preserves_holes() {
        let mut game = rigged(printed(100020318), card(Color::Red, 1));
        for t in &mut game.sides[0].treasures {
            t.up = true;
            t.seen = true;
        }
        game.sides[0].treasures[2].taken = true;
        game.play(0, 0).unwrap();
        let reveal = game.play(1, 0).unwrap();
        assert!(texts(&reveal, 1).contains(&"TW_Board\tdddd\tddtd"));
        assert!(game.sides[0].treasures.iter().all(|t| t.taken || (!t.up && !t.seen)));
        assert!(!texts(&reveal, 1).iter().any(|s| s.starts_with("TW_Face\t")));
    }

    #[test]
    fn eagle_reveals_to_both_but_admiral_peeks_only_for_the_attacker() {
        let mut game = rigged(printed(100020285), card(Color::Blue, 1));
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let said = game.choose_effect(0, Some(0)).unwrap();
        for seat in [0, 1] {
            assert_eq!(texts(&said, seat).iter().filter(|s| s.starts_with("TW_Face\t")).count(), 4);
        }
        assert_eq!(game.taken_by(0), 0);

        let mut game = rigged(printed(100020300), card(Color::Red, 1));
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let said = game.take(0, 0).unwrap();
        assert_eq!(texts(&said, 0).iter().filter(|s| s.starts_with("TW_Peek\t")).count(), 3);
        assert!(!texts(&said, 1).iter().any(|s| s.starts_with("TW_Peek\t")));
        assert!(game.sides[1].treasures.iter().all(|t| t.seen && !t.up));
    }

    #[test]
    fn reveals_choose_another_live_guardian_and_recovery_does_not_replace_the_target() {
        for (id, colour) in [(100020303, Color::Green), (100021386, Color::Red)] {
            let mut game = rigged(card(Color::Blue, 9), card(Color::Red, 1));
            game.sides[0].hand[0].id = id;
            game.sides[1].treasures[0].card.color = colour;
            game.sides[1].treasures[1].taken = true;
            game.sides[1].treasures[3].up = true;
            game.play(0, 0).unwrap();
            game.play(1, 0).unwrap();
            game.take(0, 0).unwrap();
            let row = &game.sides[1].treasures;
            assert!(!row[0].up && !row[1].up && row[2].up && row[3].up);
        }

        let mut game = rigged(printed(100020313), card(Color::Green, 2));
        for side in &mut game.sides {
            side.treasures[1].taken = true;
        }
        game.sides[1].treasures[0].card = printed(100020326);
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        game.take(0, 0).unwrap();
        assert_eq!((game.taken_by(0), game.taken_by(1)), (1, 0));
        assert!(game.sides[1].treasures[0].taken);
        assert!(!game.sides[1].treasures[1].taken);
    }

    #[test]
    fn a_wizard_recovers_only_after_paying_and_face_up_shaman_boosts_other_trolls() {
        let mut game = rigged(card(Color::Red, 2), card(Color::Green, 1));
        game.sides[0].treasures[1].taken = true;
        game.sides[0].hand[0].id = 100020351;
        game.sides[0].hand[2] = printed(100021382);
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        assert_eq!(game.taken_by(1), 1);
        game.choose_effect(0, Some(1)).unwrap();
        assert_eq!(game.taken_by(1), 0);
        assert_eq!(game.sides[0].hand.len(), 2);

        let side = &mut game.sides[0];
        let shaman = printed(100020324);
        side.treasures[0].card = shaman;
        side.treasures[0].up = true;
        let troll = printed(100020313);
        assert_eq!(side.in_play(troll).power, troll.power + 12);
        assert_eq!(side.in_play(shaman), shaman);
        assert_eq!(side.in_play(card(Color::Green, 2)).power, 2);
    }

    #[test]
    fn bixie_losing_and_troublemaker_defending_expose_the_attackers_side() {
        let mut game = rigged(card(Color::Green, 1), printed(100020322));
        game.sides[1].treasures[0].card = printed(100020339);
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let exposed = |g: &Match| g.sides[0].treasures.iter().filter(|t| t.up).count();
        assert_eq!(exposed(&game), 1);
        game.take(0, 0).unwrap();
        assert_eq!(exposed(&game), 2);
        assert!(game.sides[1].treasures.iter().all(|t| !t.up));
    }

    #[test]
    fn equal_power_and_colour_protect_the_treasure() {
        // JYoSoRzyLrI 394–396s: Hedgewig defends against Dwarven Digger, R3 vs R3.
        let mut game = rigged(card(Color::Red, 3), card(Color::Green, 1));
        game.sides[1].treasures[0].card = card(Color::Red, 3);
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let flip = game.take(0, 0).unwrap();
        assert!(texts(&flip, 0).contains(&"TW_Flip\t1\t0\t1,1,0,3\t0"));
        assert_eq!(game.taken_by(0), 0);
        assert_eq!(game.waiting(), [true, true]);
    }

    #[test]
    fn four_treasures_taken_wins_and_only_the_winner_attacks() {
        let mut game = rigged(card(Color::Blue, 6), card(Color::Red, 4));
        for slot in 0..4 {
            game.play(0, 0).unwrap();
            game.play(1, 0).unwrap();
            assert!(game.take(1, slot).is_none(), "the loser does not attack");
            assert!(game.take(0, 9).is_none(), "no such treasure");
            assert_eq!(game.result(), None);
            let said = game.take(0, slot).unwrap();
            assert!(texts(&said, 0)[0].starts_with(&format!("TW_Flip\t1\t{slot}\t1,1,0,4\t1")));
            assert!(texts(&said, 1)[0].starts_with(&format!("TW_Flip\t0\t{slot}\t")));
            assert!(game.take(0, slot).is_none(), "a taken treasure is gone");
            if game.result().is_some() {
                assert!(texts(&said, 0).contains(&"TW_Duel\t-\t-\t0"));
                assert!(texts(&said, 1).contains(&"TW_Duel\t-\t-\t0"));
            }
        }
        assert_eq!(game.result(), Some(Some(0)));
        assert_eq!((game.taken_by(0), game.taken_by(1)), (4, 0));
        assert!(game.play(0, 0).is_none() && game.waiting_on().is_none());
        let seen = game.snapshot(1);
        assert!(texts(&seen, 1).contains(&"TW_Board\ttttt\tdddd"));
        assert!(texts(&seen, 1).contains(&"TW_Phase\tlost\t433308\t0\t4"));
    }

    #[test]
    fn a_treasure_that_defends_goes_back_and_the_round_ends() {
        let mut game = rigged(card(Color::Blue, 6), card(Color::Red, 4));
        // Seat 1's treasures are green: blue loses to green.
        game.sides[1]
            .treasures
            .iter_mut()
            .for_each(|t| t.card = card(Color::Green, 1));
        game.play(0, 0).unwrap();
        game.play(1, 0).unwrap();
        let said = game.take(0, 2).unwrap();
        assert!(texts(&said, 0)[0].ends_with("\t0"), "not taken: {said:?}");
        assert!(
            texts(&said, 0).contains(&"TW_Board\tdddd\tdddd"),
            "it went back face down"
        );
        assert!(
            texts(&said, 0)
                .iter()
                .any(|text| text.starts_with("TW_Phase\tchoose"))
        );
        assert_eq!(game.sides[0].hand.len(), 4, "the played card was replaced");
        assert!(game.sides[1].treasures[2].seen);
    }

    #[test]
    fn a_tie_discards_both_cards_and_the_round_cap_ends_a_level_game() {
        let mut game = rigged(card(Color::Red, 4), card(Color::Red, 4));
        let rounds = game.content.max_rounds;
        for round in 0..rounds {
            assert_eq!(game.result(), None, "round {round}");
            game.play(1, 0).unwrap();
            let said = game.play(0, 0).unwrap();
            assert!(
                texts(&said, 0).iter().any(|text| text.ends_with("\t3")),
                "a tie: {said:?}"
            );
            assert_eq!(
                game.sides[0].hand.len(),
                4,
                "the deck recycles its discards"
            );
        }
        assert_eq!(
            game.result(),
            Some(None),
            "level on treasures: nobody's win"
        );
        assert!(texts(&game.snapshot(0), 0).contains(&"TW_Phase\tlost\t433308\t0\t0"));
    }

    #[test]
    fn computers_of_every_skill_finish_a_game_by_the_rules() {
        for skill in 0..=2 {
            for seed in 0..40 {
                let mut game = Match::new(content(), Rng::seeded(seed));
                let mut steps = 0;
                while game.result().is_none() {
                    let seat = game.waiting_on().unwrap();
                    assert!(!game.play_computer(seat, skill).is_empty());
                    steps += 1;
                    assert!(steps < 10_000, "skill {skill} seed {seed} never ends");
                }
                let (first, second) = (game.taken_by(0), game.taken_by(1));
                match game.result().unwrap() {
                    Some(winner) => {
                        let loser = game.taken_by(1 - winner);
                        assert!(game.taken_by(winner) > loser, "{first} to {second}");
                    }
                    None => assert_eq!(first, second),
                }
            }
        }
    }

    #[test]
    fn a_computer_that_remembers_goes_back_for_a_treasure_it_can_beat() {
        let mut game = rigged(card(Color::Blue, 6), card(Color::Red, 4));
        game.sides[1].treasures[3].seen = true;
        assert_eq!(game.computer_treasure(0, 1, card(Color::Blue, 6)), 3);
        // One it saw and cannot beat is left for last.
        game.sides[1].treasures[3].card = card(Color::Green, 1);
        assert_ne!(game.computer_treasure(0, 1, card(Color::Blue, 6)), 3);
    }

    #[test]
    fn bad_content_is_refused() {
        let good = (*content()).clone();
        let broken: [fn(&mut Content); 6] = [
            |c| c.deck_size = c.hand_size + c.treasures,
            |c| c.cards[1].id = c.cards[0].id,
            |c| c.cards[0].power = 13,
            |c| c.cards[0].power_per_lost_treasure = u8::MAX,
            |c| c.opponents.clear(),
            |c| c.max_rounds = 0,
        ];
        for breakage in broken {
            let mut content = good.clone();
            breakage(&mut content);
            assert!(content.validate().is_err());
        }
    }
}
