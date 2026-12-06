// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! **The touch controls**: a steering wheel and two pedals at the foot of the
//! screen, under the car, while driving.
//!
//! The wheel stands in the bottom-right corner, the brake and the gas pedals
//! in the bottom-left, the brake the wider and on the left, as in a car
//! ([`ControlsLayout::fit`]). They take the room under the car at rest, the
//! same for a screen whatever happens on it, so they never move.
//!
//! - **The wheel** is turned by a finger dragged across it: it takes hold where
//!   it touches down (anywhere on the wheel, or a little past its rim), and
//!   a drag right turns it right, to full lock at [`WHEEL_FULL_DRAG`] of its
//!   radius, wherever the finger goes after. Let go, it comes back. The car
//!   steers by how far it is turned, a share of full lock, so a little turn
//!   steers a little ([`Controls::steer`]); under [`WHEEL_DEAD`] of a turn,
//!   not at all, and the assist lines the car up.
//! - **The pedals** are held by any other finger on them, where it is now: a
//!   finger slid from the gas onto the brake lets the gas up. The gas and the
//!   brake are never down together: with fingers on both, the brake has it.
//!
//! Every finger is its own, so one thumb turns the wheel while the other
//! works the pedals; the mouse, held down, is one more finger. The keys and
//! the controls are one input (`game.rs` drives on either).
//!
//! **Drawn moving** ([`Shown`]): the wheel turns as the car's front wheels do
//! (the keys turning them, the assist bringing them back) or, held, as the
//! finger turns it; a pedal goes down when the gas or the brake is on,
//! whichever pressed it, key or finger. [`crate::hud`] draws them.

use crate::config::{
    BRAKE_PEDAL, CONTROLS_CAR_GAP, CONTROLS_MARGIN, CONTROLS_MIDDLE_GAP, CONTROLS_SIZE, GAS_PEDAL,
    PEDAL_DOWN_SECONDS, PEDAL_GAP, PEDAL_UP_SECONDS, WHEEL_DEAD, WHEEL_FOLLOW_SECONDS,
    WHEEL_FULL_DRAG, WHEEL_REACH, WHEEL_RETURN_SECONDS,
};

/// The finger the mouse stands for, held down: one no touch has.
pub(crate) const MOUSE: u64 = u64::MAX;

/// A pedal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pedal {
    /// The gas, as `Up`.
    Gas,
    /// The brake, as `Down`.
    Brake,
}

/// Where the controls stand on a screen, in drawable pixels: what is drawn,
/// and where a touch takes each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ControlsLayout {
    /// The controls' size: the wheel's diameter, which the pedals' sizes are
    /// shares of.
    pub(crate) size: f32,
    /// The wheel's centre.
    pub(crate) centre: [f32; 2],
    /// The brake pedal, `[x, y, w, h]`...
    pub(crate) brake: [f32; 4],
    /// ...and the gas pedal.
    pub(crate) gas: [f32; 4],
    /// Where a touch presses the brake, `[left, top, right, bottom]`: the
    /// pedal's column, from a little over the controls' top down past the
    /// screen's foot, and out past its left edge...
    brake_reach: [f32; 4],
    /// ...and the gas's.
    gas_reach: [f32; 4],
}

impl ControlsLayout {
    /// Where the controls stand on a screen whose safe area is `safe`
    /// (`[x, y, w, h]`), `ui` pixels to the HUD point, with the car's foot at
    /// rest at row `foot`: in the room under the car, [`CONTROLS_SIZE`] at
    /// least and at most, and narrow enough for the pedals and the wheel to
    /// stand [`CONTROLS_MIDDLE_GAP`] apart; the wheel in the bottom-right
    /// corner, the pedals in the bottom-left, all standing on the same line.
    pub(crate) fn fit(safe: [f32; 4], ui: f32, foot: f32) -> Self {
        let [x, y, w, h] = safe;
        let pt = |points: f32| points * ui;
        let margin = pt(CONTROLS_MARGIN);
        let floor = y + h - margin;
        let room = floor - (foot + pt(CONTROLS_CAR_GAP));
        let [least, most] = CONTROLS_SIZE.map(pt);
        let pedals = BRAKE_PEDAL[0] + PEDAL_GAP + GAS_PEDAL[0];
        let across = (w - 2.0 * margin - pt(CONTROLS_MIDDLE_GAP)) / (1.0 + pedals);
        let size = room.clamp(least, most).min(across).max(0.0);

        let radius = size * 0.5;
        let centre = [x + w - margin - radius, floor - radius];
        let pedal = |left: f32, [width, height]: [f32; 2]| {
            [left, floor - height * size, width * size, height * size]
        };
        let brake = pedal(x + margin, BRAKE_PEDAL);
        let gas = pedal(brake[0] + brake[2] + PEDAL_GAP * size, GAS_PEDAL);

        // Each pedal's column: from a little over the tallest pedal down past
        // the screen's foot, split halfway between the two, the gas's
        // reaching a little to its right (short of the wheel).
        let top = floor - 1.1 * size;
        let split = (brake[0] + brake[2] + gas[0]) * 0.5;
        let wheel_left = centre[0] - radius * WHEEL_REACH;
        let gas_right = gas[0] + gas[2];
        let gas_end = (gas_right + 0.25 * size).min((gas_right + wheel_left) * 0.5);
        Self {
            size,
            centre,
            brake,
            gas,
            brake_reach: [f32::NEG_INFINITY, top, split, f32::INFINITY],
            gas_reach: [split, top, gas_end, f32::INFINITY],
        }
    }

    /// The wheel's radius.
    pub(crate) fn radius(&self) -> f32 {
        self.size * 0.5
    }

    /// Whether a touch at `at` takes hold of the wheel.
    pub(crate) fn on_wheel(&self, at: [f32; 2]) -> bool {
        let (dx, dy) = (at[0] - self.centre[0], at[1] - self.centre[1]);
        self.size > 0.0 && (dx * dx + dy * dy).sqrt() <= self.radius() * WHEEL_REACH
    }

    /// The pedal a finger at `at` holds down, if any.
    pub(crate) fn pedal(&self, at: [f32; 2]) -> Option<Pedal> {
        let within = |[left, top, right, bottom]: [f32; 4]| {
            at[0] >= left && at[0] < right && at[1] >= top && at[1] < bottom
        };
        if self.size <= 0.0 {
            None
        } else if within(self.brake_reach) {
            Some(Pedal::Brake)
        } else if within(self.gas_reach) {
            Some(Pedal::Gas)
        } else {
            None
        }
    }
}

/// One finger on the screen, or the mouse held down: which ([`MOUSE`] for
/// the mouse), and where, in drawable pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Press {
    /// Which finger, for as long as it is down.
    pub(crate) id: u64,
    /// Where it is.
    pub(crate) at: [f32; 2],
}

/// The finger turning the wheel: which, and how far across it took hold.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grip {
    id: u64,
    from: f32,
}

/// How the controls are drawn this moment, each eased toward where it is
/// ([`Controls::animate`]).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Shown {
    /// How far the wheel is turned, a share of full lock, right positive.
    pub(crate) wheel: f32,
    /// How far down the gas pedal is, `0` up to `1` all the way down...
    pub(crate) gas: f32,
    /// ...and the brake pedal.
    pub(crate) brake: f32,
}

/// The controls: which fingers have hold of what this step, and how they are
/// drawn.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Controls {
    /// The finger on the wheel, if one is.
    grip: Option<Grip>,
    /// How far that finger has the wheel turned, a share of full lock.
    turn: f32,
    /// Whether the gas is held by a finger this step...
    gas: bool,
    /// ...and the brake.
    brake: bool,
    /// Whether the gas was held by a finger the step before.
    gas_was: bool,
    /// The fingers down the step before, so a new one is seen touching down.
    down: Vec<u64>,
    /// How they are drawn.
    shown: Shown,
}

impl Controls {
    /// Read a step's fingers, `presses`, on controls standing at `layout`
    /// (`None`, as off the road, for none): the finger that took hold of the
    /// wheel turns it as far as it has been dragged across; a finger touching
    /// down on the wheel, with none on it yet, takes hold of it; every other
    /// finger holds the pedal it is on now, the brake winning over the gas.
    pub(crate) fn step(&mut self, presses: &[Press], layout: Option<&ControlsLayout>) {
        let Some(layout) = layout.filter(|layout| layout.size > 0.0) else {
            *self = Self {
                shown: self.shown,
                ..Self::default()
            };
            return;
        };
        let full = (layout.radius() * WHEEL_FULL_DRAG).max(f32::EPSILON);
        self.grip = self
            .grip
            .filter(|grip| presses.iter().any(|p| p.id == grip.id));
        match self.grip {
            Some(grip) => {
                let at = presses
                    .iter()
                    .find(|p| p.id == grip.id)
                    .map_or(grip.from, |p| p.at[0]);
                self.turn = ((at - grip.from) / full).clamp(-1.0, 1.0);
            }
            None => self.turn = 0.0,
        }
        for press in presses {
            if self.grip.is_none() && !self.down.contains(&press.id) && layout.on_wheel(press.at) {
                self.grip = Some(Grip {
                    id: press.id,
                    from: press.at[0],
                });
            }
        }
        let held = |pedal| {
            presses.iter().any(|p| {
                self.grip.is_none_or(|grip| grip.id != p.id) && layout.pedal(p.at) == Some(pedal)
            })
        };
        let brake = held(Pedal::Brake);
        self.gas_was = self.gas;
        self.gas = held(Pedal::Gas) && !brake;
        self.brake = brake;
        self.down.clear();
        self.down.extend(presses.iter().map(|p| p.id));
    }

    /// Let go of everything at once, as when a run starts: nothing held, and
    /// everything drawn at rest.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// How hard the wheel steers this step, `-1` (full lock left) to `1`
    /// (full lock right): how far its finger has it turned, past
    /// [`WHEEL_DEAD`]; `0` with no finger on it.
    pub(crate) fn steer(&self) -> f32 {
        if self.grip.is_none() {
            return 0.0;
        }
        let past = (self.turn.abs() - WHEEL_DEAD).max(0.0) / (1.0 - WHEEL_DEAD);
        past * self.turn.signum()
    }

    /// Whether a finger has hold of the wheel.
    #[cfg(test)]
    pub(crate) fn holding_wheel(&self) -> bool {
        self.grip.is_some()
    }

    /// Whether a finger holds the gas down this step (never with the brake).
    pub(crate) fn gas(&self) -> bool {
        self.gas
    }

    /// Whether a finger pressed the gas this step: down now, not the step
    /// before.
    pub(crate) fn gas_pressed(&self) -> bool {
        self.gas && !self.gas_was
    }

    /// Whether a finger holds the brake down this step.
    pub(crate) fn brake(&self) -> bool {
        self.brake
    }

    /// Ease what is drawn one step of `dt` seconds toward where it is: the
    /// wheel to where its finger has it, or with none, to `wheel` (the car's
    /// front wheels, a share of full lock); each pedal down while `gas` or
    /// `brake` is on, up while it is not.
    pub(crate) fn animate(&mut self, wheel: f32, gas: bool, brake: bool, dt: f32) {
        let ease = |from: f32, to: f32, seconds: f32| {
            from + (to - from) * (1.0 - (-dt / seconds.max(f32::EPSILON)).exp())
        };
        let (to, seconds) = if self.grip.is_some() {
            (self.turn, WHEEL_FOLLOW_SECONDS)
        } else {
            (wheel.clamp(-1.0, 1.0), WHEEL_RETURN_SECONDS)
        };
        let pedal = |now: f32, down: bool| {
            if down {
                ease(now, 1.0, PEDAL_DOWN_SECONDS)
            } else {
                ease(now, 0.0, PEDAL_UP_SECONDS)
            }
        };
        self.shown = Shown {
            wheel: ease(self.shown.wheel, to, seconds),
            gas: pedal(self.shown.gas, gas),
            brake: pedal(self.shown.brake, brake),
        };
    }

    /// How the controls are drawn this moment.
    pub(crate) fn shown(&self) -> Shown {
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CONTROLS_SIZE;

    /// An upright phone, 390 by 844 points at 3 pixels each, with a notch's
    /// and a home indicator's insets, its HUD at 2.4 pixels to the point, the
    /// car's foot at 73% of the way down.
    fn phone() -> ControlsLayout {
        let (w, h) = (1170.0, 2532.0);
        let safe = [0.0, 141.0, w, h - 141.0 - 102.0];
        ControlsLayout::fit(safe, 2.4, 0.73 * h)
    }

    fn press(id: u64, at: [f32; 2]) -> Press {
        Press { id, at }
    }

    #[test]
    fn the_wheel_stands_bottom_right_and_the_pedals_bottom_left_under_the_car() {
        for (safe, ui) in [
            ([0.0, 141.0, 1170.0, 2289.0], 2.4),
            ([0.0, 0.0, 1280.0, 720.0], 1.1),
            ([141.0, 0.0, 2532.0 - 282.0, 1170.0 - 63.0], 2.4),
            ([0.0, 0.0, 2560.0, 1440.0], 2.2),
        ] {
            let [x, y, w, h] = safe;
            let foot = 0.73 * (y + h);
            let layout = ControlsLayout::fit(safe, ui, foot);
            let r = layout.radius();
            let floor = y + h - CONTROLS_MARGIN * ui;
            // The wheel in the corner, the pedals in the other, standing on
            // the same line, inside the safe area.
            assert!((layout.centre[0] + r - (x + w - CONTROLS_MARGIN * ui)).abs() < 1e-3);
            assert!((layout.centre[1] + r - floor).abs() < 1e-3);
            for pedal in [layout.brake, layout.gas] {
                assert!((pedal[1] + pedal[3] - floor).abs() < 1e-3, "{safe:?}");
                assert!(pedal[0] >= x && pedal[1] >= y, "{safe:?}");
            }
            assert!(
                layout.brake[0] + layout.brake[2] < layout.gas[0],
                "brake on the left"
            );
            assert!(layout.brake[2] > layout.gas[2], "the brake the wider");
            assert!(layout.gas[3] > layout.brake[3], "the gas the taller");
            // Apart, with room between them.
            let gap = (layout.centre[0] - r) - (layout.gas[0] + layout.gas[2]);
            assert!(gap >= CONTROLS_MIDDLE_GAP * ui - 1e-3, "{safe:?}: {gap}");
            // Their size within bounds, and under the car where there is room.
            let [least, most] = CONTROLS_SIZE.map(|p| p * ui);
            assert!(layout.size <= most + 1e-3 && layout.size > 0.0);
            if floor - foot - CONTROLS_CAR_GAP * ui >= least {
                assert!(layout.centre[1] - r >= foot, "{safe:?}: under the car");
            }
        }
    }

    #[test]
    fn a_touch_takes_the_wheel_on_it_or_just_past_its_rim_and_each_pedal_in_its_column() {
        let layout = phone();
        let r = layout.radius();
        let [cx, cy] = layout.centre;
        assert!(layout.on_wheel([cx, cy]));
        assert!(layout.on_wheel([cx - r * 1.1, cy]));
        assert!(!layout.on_wheel([cx - r * 1.3, cy]));
        assert!(!layout.on_wheel([cx, cy - r * 1.3]));
        // Each pedal: on it, over it, and under it past the safe area.
        for (pedal, rect) in [(Pedal::Brake, layout.brake), (Pedal::Gas, layout.gas)] {
            let mid = rect[0] + rect[2] * 0.5;
            for y in [
                rect[1] + rect[3] * 0.5,
                rect[1] - 0.05 * layout.size,
                2530.0,
            ] {
                assert_eq!(layout.pedal([mid, y]), Some(pedal), "{pedal:?} at {y}");
            }
        }
        // Not far over them, nor on the wheel.
        let over = layout.gas[1] + layout.gas[3] - 1.3 * layout.size;
        assert_eq!(layout.pedal([layout.gas[0], over]), None);
        assert_eq!(layout.pedal([cx, cy]), None);
    }

    #[test]
    fn a_drag_across_turns_the_wheel_to_full_lock_and_letting_go_brings_it_back() {
        let layout = phone();
        let [cx, cy] = layout.centre;
        let full = layout.radius() * WHEEL_FULL_DRAG;
        let mut controls = Controls::default();
        // Held still: straight, and under the dead zone, no steering.
        controls.step(&[press(7, [cx, cy - 40.0])], Some(&layout));
        assert!(controls.holding_wheel());
        assert_eq!(controls.steer(), 0.0);
        controls.step(
            &[press(7, [cx + WHEEL_DEAD * 0.5 * full, cy])],
            Some(&layout),
        );
        assert_eq!(controls.steer(), 0.0, "inside the dead zone");
        // Half way right steers right, a little under half.
        controls.step(&[press(7, [cx + 0.5 * full, cy])], Some(&layout));
        let half = controls.steer();
        assert!(half > 0.4 && half < 0.5, "{half}");
        // All the way left, and past it, full lock left, even off the wheel.
        controls.step(&[press(7, [cx - 3.0 * full, cy + 900.0])], Some(&layout));
        assert_eq!(controls.steer(), -1.0);
        // Let go: no hold, no steering.
        controls.step(&[], Some(&layout));
        assert!(!controls.holding_wheel());
        assert_eq!(controls.steer(), 0.0);
        // A finger that touched down elsewhere and slides on takes no hold.
        controls.step(&[press(8, [cx, 100.0])], Some(&layout));
        controls.step(&[press(8, [cx, cy])], Some(&layout));
        assert!(!controls.holding_wheel());
    }

    #[test]
    fn one_thumb_steers_while_the_other_works_the_pedals_and_the_brake_beats_the_gas() {
        let layout = phone();
        let [cx, cy] = layout.centre;
        let full = layout.radius() * WHEEL_FULL_DRAG;
        let mid = |rect: [f32; 4]| [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
        let mut controls = Controls::default();
        controls.step(&[press(1, [cx, cy])], Some(&layout));
        controls.step(
            &[press(1, [cx - full, cy]), press(2, mid(layout.gas))],
            Some(&layout),
        );
        assert_eq!(controls.steer(), -1.0);
        assert!(controls.gas() && controls.gas_pressed() && !controls.brake());
        // Held on: no longer just pressed.
        controls.step(
            &[press(1, [cx - full, cy]), press(2, mid(layout.gas))],
            Some(&layout),
        );
        assert!(controls.gas() && !controls.gas_pressed());
        // Slid onto the brake: the gas lets up.
        controls.step(
            &[press(1, [cx - full, cy]), press(2, mid(layout.brake))],
            Some(&layout),
        );
        assert!(controls.brake() && !controls.gas());
        assert_eq!(controls.steer(), -1.0, "the wheel still held");
        // A finger on each pedal: the brake has it.
        let both = [press(2, mid(layout.brake)), press(3, mid(layout.gas))];
        controls.step(&both, Some(&layout));
        assert!(controls.brake() && !controls.gas());
        // The wheel's own finger, dragged over the pedals, still only steers.
        let mut controls = Controls::default();
        controls.step(&[press(4, [cx, cy])], Some(&layout));
        controls.step(&[press(4, mid(layout.gas))], Some(&layout));
        assert!(controls.holding_wheel() && !controls.gas() && controls.steer() < 0.0);
        // A second finger touching down on the wheel while it is held takes
        // nothing.
        controls.step(
            &[press(4, mid(layout.gas)), press(5, [cx, cy])],
            Some(&layout),
        );
        assert!(!controls.gas() && !controls.brake());
        // Off the road, nothing at all.
        controls.step(&[press(4, mid(layout.gas))], None);
        assert!(!controls.holding_wheel() && !controls.gas());
    }

    #[test]
    fn what_is_drawn_follows_the_finger_the_car_s_wheels_and_the_pedals_smoothly() {
        let layout = phone();
        let [cx, cy] = layout.centre;
        let dt = 1.0 / 60.0;
        let mut controls = Controls::default();
        // The keys turning the car's front wheels: the wheel follows them.
        for _ in 0..60 {
            controls.animate(1.0, true, false, dt);
        }
        let shown = controls.shown();
        assert!(shown.wheel > 0.99, "{shown:?}");
        assert!(shown.gas > 0.99 && shown.brake < 0.01, "{shown:?}");
        // A step at a time, never a jump.
        let mut controls = Controls::default();
        controls.animate(1.0, false, true, dt);
        let first = controls.shown();
        assert!(first.wheel > 0.0 && first.wheel < 0.5, "{first:?}");
        assert!(first.brake > 0.0 && first.brake < 0.5, "{first:?}");
        // Held by a finger, the wheel goes where it has it, whatever the car's
        // wheels.
        let full = layout.radius() * WHEEL_FULL_DRAG;
        controls.step(&[press(1, [cx, cy])], Some(&layout));
        controls.step(&[press(1, [cx - full, cy])], Some(&layout));
        for _ in 0..30 {
            controls.animate(1.0, false, false, dt);
        }
        assert!(controls.shown().wheel < -0.99);
        assert!(controls.shown().brake < 0.01, "let up");
        // Reset: at rest.
        controls.reset();
        assert_eq!(controls.shown(), Shown::default());
    }
}
