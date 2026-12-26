use std::time::{SystemTime, UNIX_EPOCH};

use zeststepper_model::ChannelId;

use crate::app::App;

impl App {
    pub fn seed(&self) -> u64 {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.as_nanos() as u64);
        now.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1
    }

    pub fn random_levels(&mut self, channel: ChannelId) {
        let (pattern, mut state) = (self.pattern, self.seed());
        self.edit("Random velocities", |p| {
            let mut notes = p.pattern(pattern).map(|p| p.notes_of(channel).to_vec()).unwrap_or_default();
            for note in &mut notes {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                note.velocity = 0.4 + (state >> 40) as f32 / (1u64 << 24) as f32 * 0.6;
            }
            p.set_notes(pattern, channel, notes);
        });
    }

    pub fn groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = self.project().channels.iter().map(|c| c.group.clone()).filter(|g| !g.is_empty()).collect();
        groups.sort();
        groups.dedup();
        groups
    }

    pub fn in_group(&self, group: &str) -> bool {
        self.rack_group.as_deref().is_none_or(|shown| shown == group)
    }
}
