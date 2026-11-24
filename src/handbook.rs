// Copyright (c) 2026 NoSlopWorks. All rights reserved.

//! **The driver's handbook**: the game's rules, written up as a state's
//! driver handbook is, on three pages the main menu's DRIVER'S HANDBOOK goes
//! to ([`crate::showroom`]).
//!
//! Each page is a section: its number and title in a band across its top,
//! then its rules, each numbered within the section (1.1, 1.2...), headed in
//! capitals, and a few plain sentences; beside most, the road sign the game
//! shows for it, as a handbook pictures its signs. This module is the words
//! and which sign goes with each, pure: [`crate::hud`] sets them on the page
//! and draws the signs.

/// A road sign pictured beside a rule: the game's own signs, as the HUD and
/// the road have them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sign {
    /// A white sign, an arrow left and one right: steering.
    Steer,
    /// The "×2" sign: accelerating, the score counting double.
    Double,
    /// A white sign, an arrow down: braking.
    Brake,
    /// The stop sign: the pause button.
    Stop,
    /// The near miss's sign: a needle and its thread.
    Needle,
    /// A yellow sign, a car in a crash's burst.
    Crash,
    /// A green guide sign, the exit arrow.
    Exit,
    /// The slippery road sign: the yellow diamond, a car skidding.
    Slippery,
    /// A yellow sign, a police car, its beacons lit.
    Police,
    /// A yellow sign, a police car and an arrow sweeping past it: getting
    /// away.
    Evaded,
    /// A black sign, the rival's car in yellow, its stripe black.
    Rival,
    /// The spare life's sign: a round blue sign, a white cross.
    Life,
}

/// One rule: its number, its heading, what it says, and the sign beside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rule {
    /// Its number within its section: "1.1".
    pub(crate) number: &'static str,
    /// Its heading, in capitals.
    pub(crate) heading: &'static str,
    /// What it says.
    pub(crate) text: &'static str,
    /// The sign pictured beside it, if any.
    pub(crate) sign: Option<Sign>,
}

/// A page: a section of the handbook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Page {
    /// The section's number and name, over its title: "SECTION 1".
    pub(crate) section: &'static str,
    /// The section's title.
    pub(crate) title: &'static str,
    /// Its rules, in order.
    pub(crate) rules: &'static [Rule],
}

/// The handbook's pages, in order.
pub(crate) const PAGES: [Page; 3] = [
    Page {
        section: "SECTION 1",
        title: "CONTROLLING YOUR VEHICLE",
        rules: &[
            Rule {
                number: "1.1",
                heading: "STEERING",
                text: "Hold LEFT or RIGHT to turn the front wheels. Release, and the vehicle lines up with the road on its own. It drives itself forward, faster the longer you drive.",
                sign: Some(Sign::Steer),
            },
            Rule {
                number: "1.2",
                heading: "ACCELERATING",
                text: "Hold UP to reach twice your speed. While you hold it, every point you score counts double.",
                sign: Some(Sign::Double),
            },
            Rule {
                number: "1.3",
                heading: "BRAKING",
                text: "Tap DOWN to brake. Hold it longer than 0.3 seconds and the camera following you runs into your vehicle.",
                sign: Some(Sign::Brake),
            },
            Rule {
                number: "1.4",
                heading: "STOPPING",
                text: "Press ESCAPE, or the stop sign, to pause. Press it again to unpause.",
                sign: Some(Sign::Stop),
            },
        ],
    },
    Page {
        section: "SECTION 2",
        title: "RULES OF THE ROAD",
        rules: &[
            Rule {
                number: "2.1",
                heading: "SCORING",
                text: "You are paid for speed: 14 points a second at first, up to 45 at top speed.",
                sign: None,
            },
            Rule {
                number: "2.2",
                heading: "NEAR MISSES",
                text: "Pass between two vehicles, or a vehicle and a guardrail, with little room to spare: +100.",
                sign: Some(Sign::Needle),
            },
            Rule {
                number: "2.3",
                heading: "COLLISIONS",
                text: "At first, a glancing hit is only a bump. As your speed builds, any hit ends the run.",
                sign: Some(Sign::Crash),
            },
            Rule {
                number: "2.4",
                heading: "EXITS",
                text: "Stay in an exit-only lane past the barrels to take the ramp to the road above or below.",
                sign: Some(Sign::Exit),
            },
            Rule {
                number: "2.5",
                heading: "WET ROADS",
                text: "In the rain your vehicle slides. Steer early and gently.",
                sign: Some(Sign::Slippery),
            },
        ],
    },
    Page {
        section: "SECTION 3",
        title: "OTHER ROAD USERS",
        rules: &[
            Rule {
                number: "3.1",
                heading: "POLICE",
                text: "Pass a police car where it can see you and it gives chase. Slip by unseen in the far lane: +200.",
                sign: Some(Sign::Police),
            },
            Rule {
                number: "3.2",
                heading: "LOSING THE POLICE",
                text: "Hold UP for ten seconds, or take an exit: +1000. Let go of UP and it may spin you out.",
                sign: Some(Sign::Evaded),
            },
            Rule {
                number: "3.3",
                heading: "THE RIVAL",
                text: "A black car with a yellow stripe cuts in and brake-checks you. Brake, or change lanes. Make it crash: +300.",
                sign: Some(Sign::Rival),
            },
            Rule {
                number: "3.4",
                heading: "SPARE LIVES",
                text: "Pass close by an ambulance to take its spare life. It puts you back on the road after one crash.",
                sign: Some(Sign::Life),
            },
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_sections_each_numbered_in_order_every_rule_said_in_capitals_and_plain_words() {
        assert_eq!(PAGES.len(), 3);
        for (s, page) in PAGES.iter().enumerate() {
            assert_eq!(page.section, format!("SECTION {}", s + 1));
            assert!(!page.rules.is_empty());
            assert_eq!(page.title, page.title.to_uppercase());
            for (r, rule) in page.rules.iter().enumerate() {
                assert_eq!(rule.number, format!("{}.{}", s + 1, r + 1));
                assert_eq!(rule.heading, rule.heading.to_uppercase());
                assert!(rule.text.ends_with('.'), "{}", rule.number);
                // The HUD's font has printable ASCII alone.
                for text in [page.section, page.title, rule.heading, rule.text] {
                    assert!(text.chars().all(|c| (' '..='~').contains(&c)), "{text}");
                }
            }
        }
    }
}
