//! What happens when its user goes to a machine that has no Sofya: the app offers to put it there, and with a yes the tab goes
//! on with that machine. What goes there came with this app: see `bring` in the crate of the commands.

use std::time::Instant;

use sofya_cli::{Hop, TO_REMOVE};
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Arrival, Outcome,
    come::Word,
    machines::{Then, Wait, answer},
};
use crate::{far::Bare, missing::Missing, notice, system::offer, tab::AppEvent, view::View};

/// What waits for an answer.
pub(super) struct Offer {
    bare: Bare,
    wait: Wait,
}

/// Whether what waited for a machine is for a person who can be asked.
pub(super) const fn may_offer(wait: &Wait) -> bool {
    match &wait.then {
        Then::Show(_) => true,
        Then::Come(asker) => asker.to_nobody().is_some(),
        _ => false,
    }
}

impl App {
    /// Somebody typed `sofya` in this window, at the end of an ssh, and the shell there knows of none. It may still be there,
    /// out of what that shell looks through. A line that has it do something, as `sofya ls`, isn't done by going there: that
    /// one ends at what the shell said.
    pub(super) fn come_to_nobody(&mut self, events: &ActiveEventLoop, from: u32, missing: Missing) -> Outcome<()> {
        let view = self.tabs().flat_map(|tab| &tab.views).find(|view| view.pane.number == from);
        let ssh = view.and_then(View::front).and_then(sofya_kernel::arguments);
        let Some(ssh) = ssh.filter(|ssh| missing.is_alone && Hop::of(ssh).is_some()) else { return Ok(()) };
        self.come(events, from, Word::Nobody(missing), Some(&ssh))
    }

    /// Asks whether to put it on this machine, for what waits for that. Whoever went on with something else would type the rest of it
    /// into the question.
    pub(super) fn offer(&mut self, bare: Bare, wait: Wait) {
        let host = bare.way.last().map_or_default(Hop::host);
        if self.arrival_of(&wait) == Arrival::Aside && !self.windows.is_empty() {
            let title = format!("There's no Sofya on {host}");
            let why = "you went on before this one could offer to put it there: go there again for that";
            if let Some(caller) = wait.caller {
                caller.answer(&Err(format!("{title}, and {why}").into()));
            } else {
                self.board.add(notice::aside(&title, why), Instant::now());
            }
            return;
        }
        let there = &bare.there;
        let question = format!("Put Sofya on {host}?");
        let details = format!(
            "It isn't there yet. That machine calls itself {}, and you are {} there.\n\n\
             Two programs, sofya and sofya-server, go to ~/.local/bin there, some 5 MB. They came with this app, which brings newer ones when \
             it has them. Nothing runs there until you open a window, and no port opens.\n\n\
             To take it out again: {TO_REMOVE}",
            there.name, there.user
        );
        let (proxy, asked) = (self.proxy.clone(), bare.way.clone());
        self.offered.push(Offer { bare, wait });
        let tell = move |is_yes| drop(proxy.send_event(AppEvent::Answered(asked, is_yes)));
        offer(&question, &details, "Put It There", tell);
    }

    /// Its user answered, about the machine at the end of this `way`: another may have been asked about since.
    pub(super) fn hear_answer(&mut self, way: &[Hop], is_yes: bool) -> Outcome<()> {
        let Some(offer) = self.offered.iter().position(|offer| offer.bare.way == way) else { return Ok(()) };
        let Offer { bare, mut wait } = self.offered.remove(offer);
        if !is_yes {
            let Some(caller) = wait.caller else { return Ok(()) };
            let host = bare.way.last().map_or_default(Hop::host);
            return answer(Some(caller), Err(format!("there's no Sofya on {host}, and nothing changed there").into()));
        }
        // One who gave up meanwhile hears nothing, and the yes was for the app.
        wait.asked = Some(self.asked());
        wait.caller = wait.caller.and_then(|mut caller| caller.waits().then_some(caller));
        let host = bare.way.last().map_or_default(Hop::host);
        let begun = self.list.bring(bare);
        let Then::Come(asker) = &wait.then else {
            self.waiting.insert(begun?, wait);
            return Ok(());
        };
        let asker = asker.clone();
        let begun = begun.map(|visit| {
            self.waiting.insert(visit, wait);
            let words = format!("Sofya is on its way to {host}, and this tab goes there with it");
            self.windows.iter_mut().for_each(|window| window.await_there(asker.from, Some(words.clone())));
        });
        self.tell_there(&asker, begun);
        Ok(())
    }
}
