//! Non-blocking command queue between the button task and the PD session.
//!
//! Commands are classified so critical transitions cannot be lost behind bursts
//! of preview adjustments:
//! - [`PdCommand::Restart`] is sticky: it always succeeds, clears stale
//!   pending previews/queries, and survives session-start stale-command clears.
//! - Identical preview steps share one slot but execute individually so
//!   each step is checked against the current offer.
//! - One slot is reserved past preview steps so [`PdCommand::Confirm`] and
//!   one-shot queries still fit after a burst of alternating arrows.

use crate::buttons::PdCommand;

/// Capacity of the ordered non-restart command buffer.
pub const CAPACITY: usize = 16;

/// Bounded, coalescing queue for [`PdCommand`] delivery.
pub struct PdCommandQueue {
    // Command and remaining executions, including the next one.
    buf: [Option<(PdCommand, u8)>; CAPACITY],
    head: usize,
    len: usize,
    restart: bool,
}

impl PdCommandQueue {
    pub const fn new() -> Self {
        Self {
            buf: [None; CAPACITY],
            head: 0,
            len: 0,
            restart: false,
        }
    }

    /// Enqueue `command` without blocking. Returns `true` if accepted (or
    /// coalesced into an equivalent pending command) and `false` if rejected
    /// because a restart is already pending or the buffer is full.
    pub fn push(&mut self, command: PdCommand) -> bool {
        if command == PdCommand::Restart {
            self.restart = true;
            self.clear_stale();
            return true;
        }
        // Once a restart is pending, ignore stale previews and queries.
        if self.restart {
            return false;
        }
        if self.len != 0 {
            let last = (self.head + self.len - 1) % CAPACITY;
            if let Some((prev, count)) = &mut self.buf[last]
                && *prev == command
            {
                // Duplicate confirmations and queries are idempotent.
                if !is_preview_step(command) {
                    return true;
                }
                if *count < u8::MAX {
                    *count += 1;
                    return true;
                }
            }
        }
        // Reserve the final slot for Confirm and one-shot queries so alternating
        // arrow bursts cannot starve them.
        let limit = if is_preview_step(command) {
            CAPACITY - 1
        } else {
            CAPACITY
        };
        if self.len >= limit {
            return false;
        }
        let tail = (self.head + self.len) % CAPACITY;
        self.buf[tail] = Some((command, 1));
        self.len += 1;
        true
    }

    /// Pop the next command to execute; a pending [`PdCommand::Restart`] is
    /// always delivered first.
    pub fn pop(&mut self) -> Option<PdCommand> {
        if self.take_restart() {
            return Some(PdCommand::Restart);
        }
        if self.len == 0 {
            return None;
        }
        let (command, count) = self.buf[self.head]?;
        if count > 1 {
            self.buf[self.head] = Some((command, count - 1));
        } else {
            self.buf[self.head] = None;
            self.head = (self.head + 1) % CAPACITY;
            self.len -= 1;
        }
        Some(command)
    }

    /// Consume a pending [`PdCommand::Restart`] without disturbing anything
    /// else (already cleared when restart was queued).
    pub fn take_restart(&mut self) -> bool {
        core::mem::replace(&mut self.restart, false)
    }

    /// Discard queued preview/query commands made before a PD session started,
    /// without dropping a pending [`PdCommand::Restart`].
    pub fn clear_stale(&mut self) {
        self.head = 0;
        self.len = 0;
        self.buf = [None; CAPACITY];
    }
}

impl Default for PdCommandQueue {
    fn default() -> Self {
        Self::new()
    }
}

fn is_preview_step(command: PdCommand) -> bool {
    matches!(
        command,
        PdCommand::StepFixed(_)
            | PdCommand::PpsVoltage(_)
            | PdCommand::PpsCurrent(_)
            | PdCommand::AvsVoltage(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Regression: Restart must never be dropped when the queue is saturated by
    // previews, must clear stale queued commands, and must survive session
    // start's stale-command clear.
    #[test]
    fn restart_supersedes_full_queue_and_survives_stale_clear() {
        let mut queue = PdCommandQueue::new();
        for i in 0..CAPACITY {
            let delta = if i % 2 == 0 { 20 } else { -20 };
            queue.push(PdCommand::PpsVoltage(delta));
        }
        assert!(queue.push(PdCommand::Restart));
        assert!(!queue.push(PdCommand::QueryCable));
        queue.clear_stale();
        assert_eq!(queue.pop(), Some(PdCommand::Restart));
        assert_eq!(queue.pop(), None);
    }

    // A combined delta can exceed the offer even when the first step fits.
    // Preserve each step, including the entry preview and reversal.
    #[test]
    fn repeated_previews_share_space_but_execute_individually() {
        let mut queue = PdCommandQueue::new();
        assert!(queue.push(PdCommand::PpsVoltage(0)));
        for _ in 0..50 {
            assert!(queue.push(PdCommand::PpsVoltage(20)));
        }
        assert!(queue.push(PdCommand::PpsVoltage(-20)));
        assert!(queue.push(PdCommand::Confirm));

        assert_eq!(queue.pop(), Some(PdCommand::PpsVoltage(0)));
        for _ in 0..50 {
            assert_eq!(queue.pop(), Some(PdCommand::PpsVoltage(20)));
        }
        assert_eq!(queue.pop(), Some(PdCommand::PpsVoltage(-20)));
        assert_eq!(queue.pop(), Some(PdCommand::Confirm));
        assert_eq!(queue.pop(), None);
    }

    // Regression: alternating arrow bursts cannot starve Confirm out of the
    // final reserved slot.
    #[test]
    fn confirm_fits_after_alternating_preview_burst() {
        let mut queue = PdCommandQueue::new();
        for i in 0..CAPACITY - 1 {
            let delta = if i % 2 == 0 { 1 } else { -1 };
            assert!(queue.push(PdCommand::StepFixed(delta)));
        }
        // An opposite-sign step cannot coalesce and must leave the last slot free.
        assert!(!queue.push(PdCommand::StepFixed(-1)));
        assert!(queue.push(PdCommand::Confirm));

        let mut last = None;
        let mut count = 0;
        while let Some(command) = queue.pop() {
            last = Some(command);
            count += 1;
        }
        assert_eq!(count, CAPACITY);
        assert_eq!(last, Some(PdCommand::Confirm));
    }

    // Regression: duplicate one-shot queries coalesce rather than filling the
    // queue while the session is busy.
    #[test]
    fn duplicate_queries_coalesce() {
        let mut queue = PdCommandQueue::new();
        assert!(queue.push(PdCommand::QueryCable));
        assert!(queue.push(PdCommand::QueryCable));
        assert!(queue.push(PdCommand::QueryPort));
        assert_eq!(queue.pop(), Some(PdCommand::QueryCable));
        assert_eq!(queue.pop(), Some(PdCommand::QueryPort));
        assert_eq!(queue.pop(), None);
    }
}
