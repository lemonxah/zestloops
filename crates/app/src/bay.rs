use std::time::{Duration, Instant};

use zeststepper_audio::Group;
use zeststepper_link::{BayCommand, ChainPlugin};
use zeststepper_model::{Device, EffectSlot, SlotId, TrackId, TrackSource};

use crate::app::App;
use crate::dialogs::Dialog;
use crate::message::Message;
use crate::popups::{Item, act};

const SEEN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Sessions {
    pub current: Option<String>,
    pub names: Vec<String>,
    pub offers: bool,
}

pub struct Move {
    pub ticket: u64,
    pub slots: Vec<EffectSlot>,
    pub ends: Option<(String, String, Instant)>,
}

fn is_movable(slot: &EffectSlot) -> bool {
    slot.enabled && slot.mix == 1.0 && slot.sidechain.is_none() && slot.only_in.is_empty() && matches!(slot.device, Device::Plugin(_))
}

pub fn runs(slots: &[EffectSlot]) -> Vec<Vec<EffectSlot>> {
    slots.chunk_by(|a, b| is_movable(a) == is_movable(b)).filter(|r| is_movable(&r[0])).map(<[_]>::to_vec).collect()
}

pub fn end_of(groups: &[Group], name: &str) -> Option<TrackSource> {
    let group = groups.iter().find(|g| g.name == name)?;
    Some(TrackSource { name: name.into(), left: 0, right: group.ports.len().min(2).checked_sub(1)? })
}

impl App {
    pub fn tell_bay(&self, command: BayCommand) {
        if let Some(bay) = &self.bay {
            bay.send(command);
        }
    }

    pub fn ask_sessions(&self) {
        if self.bay_running {
            self.tell_bay(BayCommand::Sessions);
        }
    }

    pub fn sessions_known(&mut self, current: Option<String>, names: Vec<String>) {
        let offers = std::mem::take(&mut self.bay_sessions.offers);
        self.bay_sessions = Sessions { current, names, offers: false };
        let Some(wanted) = self.project().bay_session.clone().filter(|_| offers) else { return };
        if !self.bay_sessions.names.contains(&wanted) {
            self.error(format!("ZestBay has no session called {wanted}, which this project was set up with"));
        } else if self.bay_sessions.current.as_ref() != Some(&wanted) && self.dialog.is_none() {
            self.dialog = Some(Dialog::BaySession(wanted));
        }
    }

    pub fn bay_items(&self) -> Vec<Item> {
        let mut items = vec![act("window", "Show the ZestBay window", Message::ShowZestBay), Item::Gap];
        let chosen = &self.project().bay_session;
        let choice = |name: Option<&String>| {
            let text = name.map_or("No session".into(), |n| match self.bay_sessions.current.as_ref() == Some(n) {
                true => format!("{n} (open now)"),
                false => n.clone(),
            });
            act(if name == chosen.as_ref() { "right" } else { "minus" }, text, Message::BaySession(name.cloned()))
        };
        items.push(Item::Title("Session for this project".into()));
        items.push(choice(None));
        items.extend(self.bay_sessions.names.iter().map(|n| choice(Some(n))));
        items
    }

    pub fn can_move_to_bay(&self, id: TrackId) -> bool {
        self.bay_running
            && self.device.is_real()
            && self.moves.is_empty()
            && self.project().track(id).is_some_and(|t| t.frozen.is_none() && !runs(&t.slots).is_empty())
    }

    pub fn move_to_bay(&mut self, id: TrackId) {
        if !self.can_move_to_bay(id) {
            return self.error("This track has no plugins that can be moved, or ZestBay is not running");
        }
        self.save_plugin_states();
        let slots = self.project().track(id).map(|t| runs(&t.slots)).unwrap_or_default();
        for slots in slots {
            let plugins = slots.iter().filter_map(|s| match &s.device {
                Device::Plugin(p) => Some(ChainPlugin { format: p.format.clone(), uri: p.uri.clone(), params: p.params.clone() }),
                _ => None,
            });
            self.last_ticket += 1;
            self.tell_bay(BayCommand::Chain { ticket: self.last_ticket, plugins: plugins.collect() });
            self.moves.push(Move { ticket: self.last_ticket, slots, ends: None });
        }
        self.toast("ZestBay is loading the plugins");
    }

    pub fn moved_to_bay(&mut self, ticket: u64, names: Result<Vec<String>, String>) {
        let Some(at) = self.moves.iter().position(|m| m.ticket == ticket) else { return };
        match names.map(|n| n.first().cloned().zip(n.last().cloned())) {
            Ok(Some((first, last))) => self.moves[at].ends = Some((first, last, Instant::now())),
            Ok(None) => drop(self.moves.remove(at)),
            Err(message) => {
                self.moves.remove(at);
                self.error(format!("The plugins stay here. ZestBay could not take them: {message}"));
            }
        }
    }

    pub fn finish_moves(&mut self) {
        let Some(at) = self.moves.iter().position(|m| m.ends.is_some()) else { return };
        let Some((first, last, since)) = self.moves[at].ends.clone() else { return };
        let (goes_to, comes_from) = (end_of(&self.device.sinks(), &first), end_of(&self.device.sources(), &last));
        if (goes_to.is_none() || comes_from.is_none()) && since.elapsed() < SEEN {
            return;
        }
        let Move { slots, .. } = self.moves.remove(at);
        let (Some(goes_to), Some(comes_from)) = (goes_to, comes_from) else {
            return self.error(format!("The plugins stay here. {first} and {last} in ZestBay have no sound ports to connect"));
        };
        let ids: Vec<SlotId> = slots.iter().map(|s| s.id).collect();
        self.edit("Move plugins to ZestBay", |p| p.replace_with_insert(&ids, goes_to, comes_from));
        if self.slot.is_some_and(|s| ids.contains(&s)) {
            self.slot = None;
        }
        self.connect_sound();
        self.toast("The plugins now run in ZestBay. Measure the round trip of the insert to line it up");
    }
}

#[cfg(test)]
mod tests {
    use zeststepper_model::{PluginRef, Project};

    use super::*;

    fn plugin(name: &str) -> Device {
        Device::Plugin(PluginRef { format: "CLAP".into(), uri: name.into(), name: name.into(), ..PluginRef::default() })
    }

    #[test]
    fn plugins_side_by_side_are_replaced_by_one_insert() {
        let mut project = Project::empty();
        let track = project.add_track("Drums");
        for device in [plugin("a"), plugin("b"), Device::built_in("reverb"), plugin("c")] {
            project.add_effect(track, device).unwrap();
        }
        let runs = runs(&project.track(track).unwrap().slots);
        assert_eq!(runs.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
        let group = |name: &str, ports: usize| Group { name: name.into(), ports: vec![String::new(); ports] };
        let groups = [group("a", 2), group("b", 1)];
        let (to, from) = (end_of(&groups, "a").unwrap(), end_of(&groups, "b").unwrap());
        assert_eq!(((to.left, to.right), (from.left, from.right)), ((0, 1), (0, 0)));
        assert!(end_of(&groups, "c").is_none());
        let ids: Vec<SlotId> = runs[0].iter().map(|s| s.id).collect();
        let id = project.replace_with_insert(&ids, to, from).unwrap();
        let slots = &project.track(track).unwrap().slots;
        assert_eq!((slots.len(), slots[0].id), (3, id));
        assert!(crate::insert_view::is_insert(&slots[0].device) && slots[0].goes_to.as_ref().unwrap().name == "a");
    }
}
