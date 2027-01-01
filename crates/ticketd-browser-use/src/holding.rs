//! Who may act on a page. One holder at a time, and each change gets a new number: what was meant for an
//! earlier holder is refused by its number, however late it arrives.

use std::time::{Duration, Instant};

use serde::Serialize;
use uuid::Uuid;

/// A browser that its agent leaves alone closes after this time.
const IDLE: Duration = Duration::from_secs(2 * 60);

/// A page that a person holds closes this long after they last touched it.
const HELD: Duration = Duration::from_secs(15 * 60);

#[cfg_attr(
    feature = "desktop-bindings",
    derive(ts_rs::TS),
    ts(rename = "AgentBrowserHolder")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Holder {
    Agent,
    /// Paused: the page is live, and nobody acts on it.
    Nobody,
    Person,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum GivenBack {
    /// The agent's Turn still runs, so the page is the agent's again.
    ToAgent,
    /// The Turn is over. The page waits for the Turn that takes up this message. Asking again names the
    /// same one, so a double click sends one message.
    AfterMessage(Uuid),
}

#[derive(Debug)]
pub(crate) struct Holding {
    holder: Holder,
    number: u64,
    touched: Instant,
    /// The agent's Turn ended while the page was held.
    turn_over: bool,
    returning: Option<Uuid>,
}

impl Holding {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            holder: Holder::Agent,
            number: 1,
            touched: now,
            turn_over: false,
            returning: None,
        }
    }

    pub(crate) fn holder(&self) -> Holder {
        self.holder
    }

    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    /// Handed back, and the agent's next Turn hasn't picked it up yet.
    pub(crate) fn is_returning(&self) -> bool {
        self.returning.is_some()
    }

    pub(crate) fn touch(&mut self, now: Instant) {
        self.touched = now;
    }

    pub(crate) fn closes_at(&self) -> Instant {
        self.touched
            + match self.holder {
                Holder::Agent => IDLE,
                Holder::Nobody | Holder::Person => HELD,
            }
    }

    fn change(&mut self, holder: Holder, now: Instant) {
        self.holder = holder;
        self.number += 1;
        self.touched = now;
        self.returning = None;
    }

    /// Pause, or take over. Also takes back a hand back that no Turn has picked up yet.
    pub(crate) fn hold(&mut self, holder: Holder, now: Instant) {
        if self.holder != holder || self.returning.is_some() {
            self.change(holder, now);
        }
    }

    /// Whether input that a person sent as this holder still counts.
    pub(crate) fn accepts_input(&mut self, number: u64, now: Instant) -> bool {
        let accepts = self.holder == Holder::Person && self.number == number;
        if accepts {
            self.touched = now;
        }
        accepts
    }

    /// The window went away. The page never falls back to the agent.
    pub(crate) fn window_gone(&mut self, now: Instant) {
        if self.holder == Holder::Person {
            self.change(Holder::Nobody, now);
        }
    }

    pub(crate) fn give_back(&mut self, now: Instant) -> GivenBack {
        if self.holder != Holder::Agent && self.turn_over {
            let message = match self.returning {
                Some(message) => message,
                None => {
                    self.change(Holder::Nobody, now);
                    *self.returning.insert(Uuid::new_v4())
                }
            };
            return GivenBack::AfterMessage(message);
        }
        if self.holder != Holder::Agent {
            self.change(Holder::Agent, now);
        }
        GivenBack::ToAgent
    }

    /// The agent's Turn is over. True when the page stays, because a person holds it.
    pub(crate) fn turn_ended(&mut self) -> bool {
        self.turn_over = true;
        self.holder != Holder::Agent
    }

    /// A new Turn of the same agent asks for the page. It gets it only when it took up the message of the
    /// hand back.
    pub(crate) fn take_up(&mut self, opened_by: Uuid, now: Instant) -> bool {
        let taken = self.returning == Some(opened_by);
        if taken {
            self.change(Holder::Agent, now);
            self.turn_over = false;
        }
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_counts_only_for_the_person_who_holds_the_page_now() {
        let now = Instant::now();
        let mut holding = Holding::new(now);
        assert!(!holding.accepts_input(holding.number(), now));
        holding.hold(Holder::Person, now);
        let mine = holding.number();
        assert!(holding.accepts_input(mine, now));
        assert_eq!(holding.give_back(now), GivenBack::ToAgent);
        assert!(!holding.accepts_input(mine, now));
        // Taking over again is a new turn at the page. A key from the first one stays refused.
        holding.hold(Holder::Person, now);
        assert!(!holding.accepts_input(mine, now));
    }

    #[test]
    fn a_page_the_agent_holds_closes_two_minutes_after_its_last_use() {
        let now = Instant::now();
        let mut holding = Holding::new(now);
        assert_eq!(holding.closes_at(), now + Duration::from_secs(120));
        let later = now + Duration::from_secs(90);
        holding.touch(later);
        assert_eq!(holding.closes_at(), later + Duration::from_secs(120));
    }

    #[test]
    fn a_page_outlives_the_turn_only_in_a_persons_hands() {
        let now = Instant::now();
        assert!(!Holding::new(now).turn_ended());
        for holder in [Holder::Nobody, Holder::Person] {
            let mut holding = Holding::new(now);
            holding.hold(holder, now);
            assert!(holding.turn_ended());
            assert_eq!(holding.closes_at(), now + HELD);
        }
    }

    #[test]
    fn after_the_turn_only_the_message_of_the_hand_back_brings_the_agent_back() {
        let now = Instant::now();
        let mut holding = Holding::new(now);
        holding.hold(Holder::Person, now);
        holding.turn_ended();
        let GivenBack::AfterMessage(message) = holding.give_back(now) else {
            panic!("the Turn is over");
        };
        assert_eq!(holding.holder(), Holder::Nobody);
        assert_eq!(holding.give_back(now), GivenBack::AfterMessage(message));
        assert!(!holding.take_up(Uuid::new_v4(), now));
        assert!(holding.take_up(message, now));
        assert_eq!(holding.holder(), Holder::Agent);
        assert!(!holding.take_up(message, now));
    }

    #[test]
    fn a_person_can_change_their_mind_before_the_agent_is_back() {
        let now = Instant::now();
        let mut holding = Holding::new(now);
        holding.hold(Holder::Nobody, now);
        holding.turn_ended();
        let GivenBack::AfterMessage(message) = holding.give_back(now) else {
            panic!("the Turn is over");
        };
        holding.hold(Holder::Nobody, now);
        assert!(!holding.take_up(message, now));
    }

    #[test]
    fn a_vanished_window_pauses_and_never_hands_back() {
        let now = Instant::now();
        let mut holding = Holding::new(now);
        holding.window_gone(now);
        assert_eq!(holding.holder(), Holder::Agent);
        holding.hold(Holder::Person, now);
        holding.window_gone(now);
        assert_eq!(holding.holder(), Holder::Nobody);
    }
}
