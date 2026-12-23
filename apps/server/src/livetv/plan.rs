//! What to record, and what fits the tuners: [`plan`], a function of the
//! series to record, the guide, the recordings and the sources, with no
//! clock or database of its own. The recorder's one task runs it and
//! applies what it says ([`super::recordings`]).
//!
//! - A series records the airings of its title (on its channel, or any)
//!   from now on, only those the guide marks new while `new_only`, each
//!   episode once for each person: an airing is skipped when its owner has
//!   that episode recorded or to come, told by the guide's program id, else
//!   its season and episode, else its subtitle (none of them known: none
//!   skipped), or has the same airing on a copy of the channel. One to come
//!   that can't happen as scheduled (its channel gone or hidden, another
//!   program in its place in the guide) gives way to the episode's next
//!   airing, once the guide has one.
//! - Guide changes never cancel: a series' airing the guide moved (the same
//!   title within two hours on that channel) is followed, only while the
//!   guide has programs there; one asked for alone keeps its start. One
//!   that ends at another time now, at the same start, records to its new
//!   end, whoever asked for it; one under way is only ever made longer, its
//!   program found again when the guide shifts it once it has started. What
//!   the guide says of the program later (its episode, its subtitle) is told
//!   of the recording too.
//! - Each source records no more channels at once than its connections,
//!   and the server no more than [`AT_ONCE`] recordings: those under way
//!   first, then those asked for alone, then the series', the oldest asked
//!   for first. What must fit is what is left of the program itself; its
//!   padding is had where a connection is free for it, trimmed where another
//!   recording needs the connection (two programs back to back on one tuner
//!   both record). The ones that don't fit are conflicts, still scheduled,
//!   looked at again each time.
//! - Each recording is placed on a channel: its own or a copy on another
//!   source, the one it holds when under way. The recorder asks for that
//!   one first, so what records is what the plan fitted.

use std::collections::{HashMap, HashSet};

/// The most recordings under way at once on the server.
pub const AT_ONCE: usize = 8;
/// The most recordings scheduled for one person, and for the server.
pub const PER_USER: usize = 200;
pub const SCHEDULED: usize = 2000;
/// How far an airing the guide moved is followed.
pub const MOVED_WITHIN: i64 = 2 * 3600;
/// A recording is never longer than this.
pub const MAX_LENGTH: i64 = 12 * 3600;

/// `title` folded as series match it: lower case, letters and digits.
pub fn fold(title: &str) -> String {
    title.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A series to record.
#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    pub id: i64,
    pub user_id: i64,
    pub title_key: String,
    /// On this channel only; any channel when `None`.
    pub channel_id: Option<i64>,
    pub new_only: bool,
    pub padding_before: i64,
    pub padding_after: i64,
    pub created_at: i64,
}

/// A program in the guide, on a channel shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Airing {
    pub channel_id: i64,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub title_key: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub program_key: Option<String>,
    pub is_new: bool,
    /// The guide's picture of the program, if it has one.
    pub image: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Scheduled,
    Recording,
    Done,
    Failed,
    Canceled,
    /// Done, then its file was deleted: still an episode had.
    Deleted,
    /// Done, and its file isn't where it was: still an episode had.
    Missing,
}

/// Someone a recording is for.
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    pub user_id: i64,
    /// The series it came from; `None`: asked for alone.
    pub rule_id: Option<i64>,
    /// They canceled it before it was done.
    pub canceled: bool,
    /// When they asked for it, or for the series it came from: the oldest
    /// asked for fits first.
    pub since: i64,
}

/// A recording, as the database has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub id: i64,
    /// `None`: the channel is gone.
    pub channel_id: Option<i64>,
    pub start: i64,
    pub stop: i64,
    pub padding_before: i64,
    pub padding_after: i64,
    pub state: State,
    pub conflict: bool,
    pub title_key: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub program_key: Option<String>,
    pub owners: Vec<Owner>,
    /// The channel the last plan placed it on.
    pub tune_channel_id: Option<i64>,
    /// When the last plan had it record, its padding trimmed.
    pub rec: Option<(i64, i64)>,
}

impl Recording {
    /// Of another program than `airing`: another title, or another episode
    /// of it as far as can be told.
    pub fn is_other(&self, airing: &Airing) -> bool {
        Episode::of_recording(self).other(&Episode::of_airing(airing))
    }

    fn active_owners(&self) -> impl Iterator<Item = &Owner> {
        self.owners.iter().filter(|o| !o.canceled)
    }

    /// This recording as the guide tells `airing`, its program, now: the
    /// episode on then when that is another, else with what it didn't say
    /// before. What the guide no longer says is kept.
    fn told(&self, airing: &Airing) -> Recording {
        let mut told = self.clone();
        if self.is_other(airing) {
            told.subtitle.clone_from(&airing.subtitle);
            told.description.clone_from(&airing.description);
            (told.season, told.episode) = (airing.season, airing.episode);
            told.program_key.clone_from(&airing.program_key);
            return told;
        }
        let newer = |now: &Option<String>, before: &Option<String>| now.clone().or_else(|| before.clone());
        told.subtitle = newer(&airing.subtitle, &self.subtitle);
        told.description = newer(&airing.description, &self.description);
        told.program_key = newer(&airing.program_key, &self.program_key);
        if airing.episode.is_some() || self.episode.is_none() {
            (told.season, told.episode) = (airing.season.or(self.season), airing.episode);
        }
        told
    }
}

/// When a program of `start` to `stop` records with its padding: no longer
/// than [`MAX_LENGTH`].
pub fn padded(start: i64, stop: i64, padding_before: i64, padding_after: i64) -> (i64, i64) {
    let from = start - padding_before;
    (from, (stop + padding_after).min(from + MAX_LENGTH))
}

/// What is left at `now` of the program itself, no longer than
/// [`MAX_LENGTH`]: nothing once it is over and only its padding records.
fn core(start: i64, stop: i64, now: i64) -> (i64, i64) {
    let from = start.max(now);
    (from, stop.min(start + MAX_LENGTH).max(from))
}

/// Where a channel can be recorded: its source, then its copies on others
/// ([`super::LiveTv::twins`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Placement {
    /// `(channel_id, source_id)`, the channel itself first.
    pub on: Vec<(i64, i64)>,
}

/// Everything the plan is made of.
pub struct World<'a> {
    pub now: i64,
    /// The series of people who may record now.
    pub rules: &'a [Rule],
    /// The guide from now on, of the channels shown.
    pub airings: &'a [Airing],
    pub recordings: &'a [Recording],
    /// Where each channel can be recorded.
    pub channels: &'a HashMap<i64, Placement>,
    /// Each source's connections (0: no limit).
    pub sources: &'a HashMap<i64, i64>,
    /// The channel each recording under way holds the tuner of, by recording.
    pub holding: &'a HashMap<i64, i64>,
}

/// What to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Record `airing` for `user_id` (by series `rule_id`): a new
    /// recording, or the one of that airing with another owner. Placed on
    /// `place` (its channel and when it records) unless in conflict.
    Schedule {
        airing: Airing,
        user_id: i64,
        rule_id: i64,
        padding_before: i64,
        padding_after: i64,
        conflict: bool,
        place: Option<(i64, (i64, i64))>,
    },
    /// The guide moved recording `id`'s airing to `to`.
    Move { id: i64, to: Airing },
    /// The guide has recording `id`'s program end at `stop` now.
    Stop { id: i64, stop: i64 },
    /// The guide says more, or something else, of recording `id`'s program
    /// now.
    Tell {
        id: i64,
        subtitle: Option<String>,
        description: Option<String>,
        season: Option<i64>,
        episode: Option<i64>,
        program_key: Option<String>,
    },
    /// Recording `id` can't happen as scheduled and `user_id`'s series
    /// records its episode at another airing: it is no longer theirs.
    LetGo { id: i64, user_id: i64 },
    /// Recording `id` doesn't fit the tuners at its time, or fits again.
    Conflict { id: i64, conflict: bool },
    /// Recording `id` records from `channel_id` (its own or a copy), over
    /// `window`: its padding as the connections leave room for it.
    Place { id: i64, channel_id: i64, window: (i64, i64) },
}

/// What tells an episode apart, for a series to record it once.
struct Episode<'a> {
    title_key: &'a str,
    program_key: Option<&'a str>,
    numbers: Option<(i64, i64)>,
    subtitle: Option<String>,
}

impl<'a> Episode<'a> {
    fn of_airing(a: &'a Airing) -> Self {
        Episode {
            title_key: &a.title_key,
            program_key: a.program_key.as_deref(),
            numbers: a.season.zip(a.episode),
            subtitle: a.subtitle.as_deref().map(fold).filter(|s| !s.is_empty()),
        }
    }

    fn of_recording(r: &'a Recording) -> Self {
        Episode {
            title_key: &r.title_key,
            program_key: r.program_key.as_deref(),
            numbers: r.season.zip(r.episode),
            subtitle: r.subtitle.as_deref().map(fold).filter(|s| !s.is_empty()),
        }
    }

    /// The same episode: by the guide's id when both have one, else by
    /// season and episode, else by subtitle; never when nothing tells.
    fn same(&self, other: &Episode<'_>) -> bool {
        if self.title_key != other.title_key {
            return false;
        }
        if let (Some(a), Some(b)) = (self.program_key, other.program_key) {
            return a == b;
        }
        if let (Some(a), Some(b)) = (self.numbers, other.numbers) {
            return a == b;
        }
        matches!((&self.subtitle, &other.subtitle), (Some(a), Some(b)) if a == b)
    }

    /// Another episode, as far as can be told: what tells them apart (the
    /// guide's id, else the numbers, else the subtitle) differs.
    fn other(&self, other: &Episode<'_>) -> bool {
        if self.title_key != other.title_key {
            return true;
        }
        if let (Some(a), Some(b)) = (self.program_key, other.program_key) {
            return a != b;
        }
        if let (Some(a), Some(b)) = (self.numbers, other.numbers) {
            return a != b;
        }
        matches!((&self.subtitle, &other.subtitle), (Some(a), Some(b)) if a != b)
    }
}

/// A recording to place on the tuners: one there, or one to schedule.
struct Wanted {
    /// The recording's id; `None` for the `n`th schedule.
    id: Option<i64>,
    schedule: Option<usize>,
    channel_id: Option<i64>,
    /// The program itself, which must fit.
    core: (i64, i64),
    /// With all of its padding, had where it fits.
    padded: (i64, i64),
    /// The channel it is on now (held, or placed before): tried first.
    prefer: Option<i64>,
    under_way: bool,
    since: i64,
    alone: bool,
    conflict: bool,
    /// Where the last plan placed it, to say only what changed.
    placed_before: Option<(i64, (i64, i64))>,
}

pub fn plan(world: &World<'_>) -> Vec<Change> {
    let now = world.now;
    let mut changes = Vec::new();
    // The airings taken, moved recordings' new times among them.
    let mut taken: HashSet<(i64, i64)> =
        world.recordings.iter().filter_map(|r| r.channel_id.map(|c| (c, r.start))).collect();
    let mut on_channel: HashMap<i64, Vec<&Airing>> = HashMap::new();
    for a in world.airings {
        on_channel.entry(a.channel_id).or_default().push(a);
    }

    // Airings the guide moved, followed while it has programs there. Each
    // move frees the time it left, which another may move to: again until
    // none moves.
    let mut moved: HashMap<i64, &Airing> = HashMap::new();
    loop {
        let mut any = false;
        for r in world.recordings {
            let Some(channel) = r.channel_id else { continue };
            let series_only = r.active_owners().next().is_some() && r.active_owners().all(|o| o.rule_id.is_some());
            if moved.contains_key(&r.id)
                || r.state != State::Scheduled
                || !series_only
                || r.start - r.padding_before <= now
            {
                continue;
            }
            let airings = on_channel.get(&channel).map(Vec::as_slice).unwrap_or_default();
            let around = |a: &&&Airing| a.stop > r.start - MOVED_WITHIN && a.start < r.stop + MOVED_WITHIN;
            // Still there: the same title at its time, not another episode of
            // it (the guide shifted the series' airings along).
            let episode = Episode::of_recording(r);
            if !airings.iter().any(|a| around(&a))
                || airings.iter().any(|a| a.start == r.start && !Episode::of_airing(a).other(&episode))
            {
                continue;
            }
            let nearest = airings
                .iter()
                .filter(|a| a.title_key == r.title_key && a.start > now && (a.start - r.start).abs() <= MOVED_WITHIN)
                .filter(|a| !Episode::of_airing(a).other(&episode))
                .filter(|a| !taken.contains(&(channel, a.start)))
                .min_by_key(|a| ((a.start - r.start).abs(), a.start));
            if let Some(to) = nearest {
                taken.remove(&(channel, r.start));
                taken.insert((channel, to.start));
                moved.insert(r.id, to);
                changes.push(Change::Move { id: r.id, to: (*to).clone() });
                any = true;
            }
        }
        if !any {
            break;
        }
    }

    // What the guide says of their programs now: days ahead it often has a
    // title alone, and what is on at its time is what a recording records.
    let recordings: Vec<Recording> = world
        .recordings
        .iter()
        .map(|r| {
            let there = r
                .channel_id
                .filter(|_| !moved.contains_key(&r.id) && matches!(r.state, State::Scheduled | State::Recording))
                .and_then(|c| on_channel.get(&c))
                .and_then(|on| on.iter().find(|a| a.start == r.start && a.title_key == r.title_key));
            let Some(airing) = there else { return r.clone() };
            let told = r.told(airing);
            if told != *r {
                changes.push(Change::Tell {
                    id: r.id,
                    subtitle: told.subtitle.clone(),
                    description: told.description.clone(),
                    season: told.season,
                    episode: told.episode,
                    program_key: told.program_key.clone(),
                });
            }
            told
        })
        .collect();
    let recordings = recordings.as_slice();
    let by_airing: HashMap<(i64, i64), &Recording> =
        recordings.iter().filter_map(|r| r.channel_id.map(|c| ((c, r.start), r))).collect();

    // Those to come that can't happen as scheduled: their channel is gone or
    // hidden, or the guide has another program at their time.
    let lost: HashSet<i64> = recordings
        .iter()
        .filter(|r| r.state == State::Scheduled && !moved.contains_key(&r.id))
        .filter(|r| {
            let Some(channel) = r.channel_id.filter(|c| world.channels.contains_key(c)) else { return true };
            let on = on_channel.get(&channel).map(Vec::as_slice).unwrap_or_default();
            on.iter().any(|a| a.start <= r.start && a.stop > r.start)
                && !on.iter().any(|a| a.title_key == r.title_key && a.start < r.stop && a.stop > r.start)
        })
        .map(|r| r.id)
        .collect();

    // Programs that end at another time now (a match gone long): recorded to
    // their new end. One under way is never cut short by the guide, and is
    // followed when the guide has its program start at another time now.
    let mut ends: HashMap<i64, i64> = HashMap::new();
    for r in recordings {
        let Some(channel) = r.channel_id else { continue };
        if moved.contains_key(&r.id)
            || !matches!(r.state, State::Scheduled | State::Recording)
            || r.active_owners().next().is_none()
        {
            continue;
        }
        let episode = Episode::of_recording(r);
        let on = on_channel.get(&channel).map(Vec::as_slice).unwrap_or_default();
        let now_ends = on
            .iter()
            .find(|a| a.start == r.start && !Episode::of_airing(a).other(&episode))
            .or_else(|| {
                on.iter()
                    .filter(|a| r.state == State::Recording && a.start < r.stop && a.stop > r.start)
                    .filter(|a| !Episode::of_airing(a).other(&episode))
                    .min_by_key(|a| (a.start - r.start).abs())
            })
            .map(|a| a.stop)
            .filter(|stop| *stop > r.stop || (r.state == State::Scheduled && *stop > r.start && *stop < r.stop));
        if let Some(stop) = now_ends {
            ends.insert(r.id, stop);
            changes.push(Change::Stop { id: r.id, stop });
        }
    }

    // Each person's recordings, to tell the episodes they have apart.
    // Each recording's episode, folded once rather than for each airing.
    let mut theirs: HashMap<i64, Vec<(&Recording, Episode<'_>)>> = HashMap::new();
    for r in recordings {
        if matches!(r.state, State::Failed | State::Canceled) {
            continue;
        }
        for o in r.active_owners() {
            theirs.entry(o.user_id).or_default().push((r, Episode::of_recording(r)));
        }
    }
    let mut declined: HashMap<i64, Vec<Episode<'_>>> = HashMap::new();
    for r in recordings {
        for o in r.owners.iter().filter(|o| o.canceled) {
            declined.entry(o.user_id).or_default().push(Episode::of_recording(r));
        }
    }
    let to_come = |r: &Recording| matches!(r.state, State::Scheduled | State::Recording);
    let mut scheduled_by: HashMap<i64, usize> = HashMap::new();
    for (user, list) in &theirs {
        scheduled_by.insert(*user, list.iter().filter(|(r, _)| r.state == State::Scheduled).count());
    }
    let mut scheduled =
        recordings.iter().filter(|r| r.state == State::Scheduled && r.active_owners().next().is_some()).count();

    // The series' airings, oldest series first, each airing in time order.
    let mut rules: Vec<&Rule> = world.rules.iter().collect();
    rules.sort_by_key(|r| (r.created_at, r.id));
    let mut airings: Vec<&Airing> = world.airings.iter().filter(|a| a.stop > now + 60).collect();
    airings.sort_by_key(|a| (a.start, a.channel_id));
    // What each person gets in this plan: `(user, airing)`.
    let mut planned: Vec<(i64, &Airing, &Rule)> = Vec::new();
    // The lost ones their series records at another airing: `(recording, user)`.
    let mut let_go: HashSet<(i64, i64)> = HashSet::new();
    for rule in rules {
        for a in &airings {
            if a.title_key != rule.title_key
                || rule.channel_id.is_some_and(|c| c != a.channel_id)
                || (rule.new_only && !a.is_new)
                || !world.channels.contains_key(&a.channel_id)
            {
                continue;
            }
            // The airing has a recording already: theirs, canceled by them,
            // one done or failed, or another program's (asked for alone
            // before the guide changed): not joined. One canceled or failed
            // of another program gives up its place.
            if let Some(r) = by_airing.get(&(a.channel_id, a.start))
                && !(matches!(r.state, State::Canceled | State::Failed) && r.is_other(a))
            {
                let mine = r.owners.iter().any(|o| o.user_id == rule.user_id);
                if mine || !matches!(r.state, State::Scheduled | State::Canceled) || r.title_key != a.title_key {
                    continue;
                }
            }
            let episode = Episode::of_airing(a);
            let copies = &world.channels[&a.channel_id].on;
            // An episode they canceled isn't scheduled again at another time either.
            let declined = declined.get(&rule.user_id).into_iter().flatten().any(|e| e.same(&episode));
            let have = declined
                || theirs.get(&rule.user_id).into_iter().flatten().any(|(r, e)| {
                    !lost.contains(&r.id)
                        && (e.same(&episode)
                            || (to_come(r)
                                && r.start == a.start
                                && r.channel_id.is_some_and(|c| copies.iter().any(|(id, _)| *id == c)))
                            // Under way, and shifted by the guide since it started.
                            || (r.state == State::Recording
                                && r.channel_id == Some(a.channel_id)
                                && a.start < r.stop
                                && a.stop > r.start
                                && !e.other(&episode)))
                });
            let planned_now = planned.iter().any(|(user, b, _)| {
                *user == rule.user_id
                    && (Episode::of_airing(b).same(&episode)
                        || (b.start == a.start && copies.iter().any(|(id, _)| *id == b.channel_id)))
            });
            if have || planned_now {
                continue;
            }
            let count = scheduled_by.entry(rule.user_id).or_insert(0);
            if *count >= PER_USER || scheduled >= SCHEDULED {
                break;
            }
            *count += 1;
            // Another person's of the same airing gains an owner: not a recording more.
            if !by_airing.get(&(a.channel_id, a.start)).is_some_and(|r| r.state == State::Scheduled) {
                scheduled += 1;
            }
            planned.push((rule.user_id, a, rule));
            for (r, e) in theirs.get(&rule.user_id).into_iter().flatten().filter(|(r, _)| lost.contains(&r.id)) {
                let series = r.active_owners().any(|o| o.user_id == rule.user_id && o.rule_id.is_some());
                let it = e.same(&episode) || (r.start == a.start && r.title_key == a.title_key);
                if series && it && let_go.insert((r.id, rule.user_id)) {
                    changes.push(Change::LetGo { id: r.id, user_id: rule.user_id });
                }
            }
        }
    }

    // What fits the tuners: those under way first, then those asked for
    // alone, then the series', the oldest asked for first.
    let mut wanted: Vec<Wanted> = Vec::new();
    for r in recordings {
        let active = r.active_owners().any(|o| !let_go.contains(&(r.id, o.user_id)));
        if !active || !to_come(r) {
            continue;
        }
        let (start, stop) = match moved.get(&r.id) {
            Some(to) => (to.start, to.stop),
            None => (r.start, ends.get(&r.id).copied().unwrap_or(r.stop)),
        };
        let padded = padded(start, stop, r.padding_before, r.padding_after);
        if padded.1 <= now {
            continue;
        }
        let first = r.active_owners().min_by_key(|o| (o.rule_id.is_some(), o.since));
        wanted.push(Wanted {
            id: Some(r.id),
            schedule: None,
            channel_id: r.channel_id,
            core: core(start, stop, now),
            padded,
            prefer: world.holding.get(&r.id).copied().or(r.tune_channel_id),
            under_way: r.state == State::Recording,
            since: first.map_or(i64::MAX, |o| o.since),
            alone: first.is_some_and(|o| o.rule_id.is_none()),
            conflict: r.conflict,
            placed_before: r.tune_channel_id.zip(r.rec),
        });
    }
    let mut schedules: Vec<Scheduling<'_>> = Vec::new();
    for (user, a, rule) in &planned {
        let existing = by_airing.get(&(a.channel_id, a.start)).filter(|r| r.state == State::Scheduled);
        if let Some(r) = existing.filter(|r| r.active_owners().next().is_some()) {
            // Placed as the recording it joins.
            schedules.push(((*a).clone(), *user, rule, r.conflict, None));
            continue;
        }
        wanted.push(Wanted {
            id: existing.map(|r| r.id),
            schedule: Some(schedules.len()),
            channel_id: Some(a.channel_id),
            core: core(a.start, a.stop, now),
            padded: padded(a.start, a.stop, rule.padding_before, rule.padding_after),
            prefer: existing.and_then(|r| r.tune_channel_id),
            under_way: false,
            since: rule.created_at,
            alone: false,
            conflict: false,
            placed_before: None,
        });
        schedules.push(((*a).clone(), *user, rule, false, None));
    }
    wanted.sort_by_key(|w| (!w.under_way, !w.alone, w.since, w.padded.0));

    // The programs first: each on the first of its channels with a
    // connection for it, the one it is on now first.
    let mut on_source: HashMap<i64, Vec<Placed>> = HashMap::new();
    let mut cores: Vec<(i64, i64)> = Vec::new();
    // For each wanted, where it went: its channel and source.
    let mut went: Vec<Option<(i64, i64)>> = vec![None; wanted.len()];
    for (i, w) in wanted.iter().enumerate() {
        let Some(placement) = w.channel_id.and_then(|c| world.channels.get(&c)) else {
            // The channel is gone: nothing to place, nor a conflict. One that
            // still has its connection goes on, and takes its place.
            if w.id.is_some_and(|id| world.holding.contains_key(&id)) {
                cores.push(w.core);
            }
            continue;
        };
        if overlapping(&cores, w.core) >= AT_ONCE {
            continue;
        }
        let mut on: Vec<(i64, i64)> = placement.on.clone();
        if let Some(at) = w.prefer.and_then(|p| on.iter().position(|(c, _)| *c == p)) {
            let first = on.remove(at);
            on.insert(0, first);
        }
        for (channel, source) in on {
            let max = world.sources.get(&source).copied().unwrap_or(1);
            let windows: Vec<Placed> = on_source.get(&source).cloned().unwrap_or_default();
            if max <= 0 || channels_at_once(&windows, channel, w.core) <= max as usize {
                on_source.entry(source).or_default().push((channel, w.core));
                cores.push(w.core);
                went[i] = Some((channel, source));
                break;
            }
        }
    }

    // Then the padding, in the same order: each has its own where a
    // connection is free then, and gives way where it isn't.
    let mut windows: Vec<Option<(i64, i64)>> = wanted.iter().map(|w| Some(w.core)).collect();
    for (i, w) in wanted.iter().enumerate() {
        let Some((channel, source)) = went[i] else {
            windows[i] = None;
            continue;
        };
        let max = world.sources.get(&source).copied().unwrap_or(1);
        // The others on this source as they record now: the ones before
        // with their padding, the ones after with their program alone.
        let others: Vec<Placed> = (0..wanted.len())
            .filter(|j| *j != i)
            .filter_map(|j| match (went[j], windows[j]) {
                (Some((c, s)), Some(win)) if s == source => Some((c, win)),
                _ => None,
            })
            .collect();
        let fits = |window: (i64, i64)| {
            window.0 >= window.1 || max <= 0 || channels_at_once(&others, channel, window) <= max as usize
        };
        let mut from = w.padded.0;
        if !fits((from, w.core.0)) {
            // Up to the end of what is in the way, before the program starts.
            from = others
                .iter()
                .filter(|(c, win)| *c != channel && win.0 < w.core.0 && win.1 > from)
                .map(|(_, win)| win.1)
                .max()
                .unwrap_or(w.core.0)
                .min(w.core.0);
        }
        let mut until = w.padded.1;
        if !fits((w.core.1, until)) {
            until = others
                .iter()
                .filter(|(c, win)| *c != channel && win.1 > w.core.1 && win.0 < until)
                .map(|(_, win)| win.0)
                .min()
                .unwrap_or(w.core.1)
                .max(w.core.1);
        }
        windows[i] = Some((from, until));
    }

    for (i, w) in wanted.iter().enumerate() {
        let gone = w.channel_id.and_then(|c| world.channels.get(&c)).is_none();
        let conflict = !gone && went[i].is_none();
        let place = went[i].zip(windows[i]).map(|((channel, _), window)| (channel, window));
        match (w.schedule, w.id) {
            (Some(n), _) => {
                schedules[n].3 = conflict;
                schedules[n].4 = place;
            }
            (None, Some(id)) => {
                if conflict != w.conflict {
                    changes.push(Change::Conflict { id, conflict });
                }
                if let Some((channel_id, window)) = place
                    && w.placed_before != place
                {
                    changes.push(Change::Place { id, channel_id, window });
                }
            }
            _ => {}
        }
    }
    for (airing, user_id, rule, conflict, place) in schedules {
        changes.push(Change::Schedule {
            airing,
            user_id,
            rule_id: rule.id,
            padding_before: rule.padding_before,
            padding_after: rule.padding_after,
            conflict,
            place,
        });
    }
    changes
}

/// A schedule being made: the airing, whose, by which series, whether it
/// is in conflict, and where it is placed.
type Scheduling<'a> = (Airing, i64, &'a Rule, bool, Option<(i64, (i64, i64))>);

/// A recording placed on a source: its channel, and when it records.
type Placed = (i64, (i64, i64));

/// How many of `windows` overlap `window` at its busiest moment.
pub(super) fn overlapping(windows: &[(i64, i64)], window: (i64, i64)) -> usize {
    let mut busiest = 0;
    for at in std::iter::once(window.0).chain(windows.iter().map(|w| w.0)).filter(|t| *t >= window.0 && *t < window.1) {
        busiest = busiest.max(windows.iter().filter(|w| w.0 <= at && at < w.1).count());
    }
    busiest
}

/// How many channels a source would pull at once, at the busiest moment of
/// `window`, with `channel` recorded then: recordings of one channel share
/// its tuner.
fn channels_at_once(placed: &[Placed], channel: i64, window: (i64, i64)) -> usize {
    let starts = std::iter::once(window.0).chain(placed.iter().map(|(_, w)| w.0));
    let mut busiest = 0;
    for at in starts.filter(|t| *t >= window.0 && *t < window.1) {
        let mut on: HashSet<i64> = placed.iter().filter(|(_, w)| w.0 <= at && at < w.1).map(|(c, _)| *c).collect();
        on.insert(channel);
        busiest = busiest.max(on.len());
    }
    busiest
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    fn airing(channel_id: i64, start: i64, title: &str) -> Airing {
        Airing {
            channel_id,
            start: NOW + start,
            stop: NOW + start + 1800,
            title: title.to_owned(),
            title_key: fold(title),
            is_new: true,
            ..Default::default()
        }
    }

    fn rule(id: i64, user_id: i64, title: &str) -> Rule {
        Rule {
            id,
            user_id,
            title_key: fold(title),
            channel_id: None,
            new_only: true,
            padding_before: 60,
            padding_after: 180,
            created_at: id,
        }
    }

    fn recording(id: i64, a: &Airing, state: State, owners: &[(i64, Option<i64>)]) -> Recording {
        Recording {
            id,
            channel_id: Some(a.channel_id),
            start: a.start,
            stop: a.stop,
            padding_before: 60,
            padding_after: 180,
            state,
            conflict: false,
            title_key: a.title_key.clone(),
            subtitle: a.subtitle.clone(),
            description: a.description.clone(),
            season: a.season,
            episode: a.episode,
            program_key: a.program_key.clone(),
            owners: owners
                .iter()
                .map(|(user_id, rule_id)| Owner { user_id: *user_id, rule_id: *rule_id, canceled: false, since: id })
                .collect(),
            tune_channel_id: None,
            rec: None,
        }
    }

    /// Channels 1 to 10 on source 1, 11 to 20 on source 2.
    fn channels() -> HashMap<i64, Placement> {
        (1..=10)
            .map(|c| (c, Placement { on: vec![(c, 1)] }))
            .chain((11..=20).map(|c| (c, Placement { on: vec![(c, 2)] })))
            .collect()
    }

    fn sources(one: i64, two: i64) -> HashMap<i64, i64> {
        HashMap::from([(1, one), (2, two)])
    }

    fn run(rules: &[Rule], airings: &[Airing], recordings: &[Recording], sources: &HashMap<i64, i64>) -> Vec<Change> {
        let channels = channels();
        let holding = HashMap::new();
        plan(&World { now: NOW, rules, airings, recordings, channels: &channels, sources, holding: &holding })
    }

    /// What the plan says but where it places each recording ([`placed`]).
    fn unplaced(changes: Vec<Change>) -> Vec<Change> {
        changes.into_iter().filter(|c| !matches!(c, Change::Place { .. })).collect()
    }

    /// `(channel_id, start - NOW, user_id, conflict)` of each schedule.
    fn scheduled(changes: &[Change]) -> Vec<(i64, i64, i64, bool)> {
        changes
            .iter()
            .filter_map(|c| match c {
                Change::Schedule { airing, user_id, conflict, .. } => {
                    Some((airing.channel_id, airing.start - NOW, *user_id, *conflict))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn titles_are_folded_to_letters_and_digits() {
        assert_eq!(fold("The Great British Bake Off!"), "thegreatbritishbakeoff");
        assert_eq!(fold("Señor  Ávila: 24/7"), "señorávila247");
        assert_eq!(fold("  "), "");
    }

    #[test]
    fn a_series_records_its_new_airings_on_its_channel_or_any() {
        let mut old = airing(2, 7200, "News at Ten");
        old.is_new = false;
        let airings = [
            airing(1, 600, "News at Ten"),
            old,
            airing(3, 3600, "news AT ten"),
            airing(1, 1200, "Weather"),
            // Over within the minute: too late.
            Airing { stop: NOW + 30, ..airing(4, -1770, "News at Ten") },
        ];
        let changes = run(&[rule(1, 7, "News at Ten")], &airings, &[], &sources(4, 4));
        assert_eq!(scheduled(&changes), [(1, 600, 7, false), (3, 3600, 7, false)]);
        // Repeats too, on its channel only.
        let r = Rule { new_only: false, channel_id: Some(2), ..rule(1, 7, "News at Ten") };
        assert_eq!(scheduled(&run(&[r], &airings, &[], &sources(4, 4))), [(2, 7200, 7, false)]);
    }

    #[test]
    fn an_episode_is_recorded_once_by_its_id_numbers_or_subtitle() {
        let ep = |channel, start, key: Option<&str>, se: Option<(i64, i64)>, sub: Option<&str>| Airing {
            program_key: key.map(str::to_owned),
            season: se.map(|(s, _)| s),
            episode: se.map(|(_, e)| e),
            subtitle: sub.map(str::to_owned),
            ..airing(channel, start, "Show")
        };
        let airings = [
            // The guide's id tells first: these two are one episode, whatever their numbers.
            ep(1, 0, Some("EP1.0001"), Some((1, 1)), None),
            ep(2, 3600, Some("EP1.0001"), Some((9, 9)), None),
            // Then season and episode.
            ep(1, 7200, None, Some((1, 2)), Some("A")),
            ep(2, 10800, None, Some((1, 2)), Some("B")),
            // Then the subtitle, folded.
            ep(1, 14400, None, None, Some("The Pilot")),
            ep(2, 18000, None, None, Some("the pilot!")),
            // Nothing tells: each recorded.
            ep(1, 21600, None, None, None),
            ep(2, 25200, None, None, None),
        ];
        let changes = run(&[rule(1, 7, "Show")], &airings, &[], &sources(4, 4));
        let starts: Vec<i64> = scheduled(&changes).iter().map(|s| s.1).collect();
        assert_eq!(starts, [0, 7200, 14400, 21600, 25200]);
        // One recorded already, by its owner: not again; another's doesn't count.
        let done = recording(9, &airings[0], State::Done, &[(7, None)]);
        let changes = run(&[rule(1, 7, "Show"), rule(2, 8, "Show")], &airings[..2], &[done], &sources(4, 4));
        assert_eq!(scheduled(&changes), [(2, 3600, 8, false)]);
        // A failed one is recorded again.
        let failed = recording(9, &airings[0], State::Failed, &[(7, None)]);
        let changes = run(&[rule(1, 7, "Show")], &airings[1..2], &[failed], &sources(4, 4));
        assert_eq!(scheduled(&changes), [(2, 3600, 7, false)]);
    }

    #[test]
    fn an_airing_on_a_copy_of_the_channel_at_the_same_time_is_one() {
        let channels: HashMap<i64, Placement> = HashMap::from([
            (1, Placement { on: vec![(1, 1), (11, 2)] }),
            (11, Placement { on: vec![(11, 2), (1, 1)] }),
        ]);
        let airings = [airing(1, 600, "Show"), airing(11, 600, "Show")];
        let rules = [rule(1, 7, "Show")];
        let srcs = sources(1, 1);
        let world = World {
            now: NOW,
            rules: &rules,
            airings: &airings,
            recordings: &[],
            channels: &channels,
            sources: &srcs,
            holding: &HashMap::new(),
        };
        assert_eq!(scheduled(&plan(&world)), [(1, 600, 7, false)]);
    }

    #[test]
    fn a_canceled_airing_isnt_scheduled_again_and_another_person_joins_one() {
        let a = Airing { program_key: Some("EP0001".into()), ..airing(1, 600, "Show") };
        let mut canceled = recording(5, &a, State::Canceled, &[(7, Some(1))]);
        canceled.owners[0].canceled = true;
        assert!(
            scheduled(&run(&[rule(1, 7, "Show")], std::slice::from_ref(&a), &[canceled.clone()], &sources(1, 1)))
                .is_empty()
        );
        // Nor the same episode at another time.
        let rerun = Airing { channel_id: 2, start: NOW + 7200, stop: NOW + 9000, ..a.clone() };
        let again = run(&[rule(1, 7, "Show")], &[a.clone(), rerun], std::slice::from_ref(&canceled), &sources(1, 2));
        assert!(scheduled(&again).is_empty(), "{again:?}");
        // Someone else's series takes it up again.
        assert_eq!(
            scheduled(&run(&[rule(2, 8, "Show")], std::slice::from_ref(&a), &[canceled], &sources(1, 1))),
            [(1, 600, 8, false)]
        );
        // Scheduled for one, it gains the other as an owner.
        let theirs = recording(5, &a, State::Scheduled, &[(7, Some(1))]);
        let changes = run(&[rule(1, 7, "Show"), rule(2, 8, "Show")], &[a], &[theirs], &sources(1, 1));
        assert_eq!(scheduled(&changes), [(1, 600, 8, false)]);
    }

    #[test]
    fn a_program_canceled_or_failed_gives_its_place_to_the_one_the_guide_has_there_now() {
        for state in [State::Canceled, State::Failed] {
            let mut before = recording(5, &airing(1, 600, "Before"), state, &[(7, None)]);
            before.owners[0].canceled = true;
            let show = airing(1, 600, "Show");
            let changes = run(&[rule(1, 7, "Show")], &[show], &[before], &sources(1, 1));
            assert_eq!(scheduled(&changes), [(1, 600, 7, false)], "{state:?}");
        }
        // One done keeps its place.
        let done = recording(5, &airing(1, 600, "Before"), State::Done, &[(7, None)]);
        let changes = run(&[rule(1, 7, "Show")], &[airing(1, 600, "Show")], &[done], &sources(1, 1));
        assert!(scheduled(&changes).is_empty());
    }

    #[test]
    fn recordings_beyond_a_sources_connections_are_conflicts() {
        // One connection: two channels at once don't fit; the same channel twice does.
        let airings = [airing(1, 600, "A"), airing(2, 900, "B"), airing(1, 2400, "C")];
        let rules = [rule(1, 7, "A"), rule(2, 7, "B"), rule(3, 7, "C")];
        assert_eq!(
            scheduled(&run(&rules, &airings, &[], &sources(1, 1))),
            [(1, 600, 7, false), (2, 900, 7, true), (1, 2400, 7, false)]
        );
        // Under way comes first, then the oldest asked for, one alone before a series'.
        let under_way = recording(9, &airings[1], State::Recording, &[(8, Some(5))]);
        let changes = run(&rules[..1], &airings[..1], std::slice::from_ref(&under_way), &sources(1, 1));
        assert_eq!(scheduled(&changes), [(1, 600, 7, true)]);
        let mut alone = recording(10, &airings[1], State::Scheduled, &[(8, None)]);
        alone.owners[0].since = 1;
        let mut series = recording(11, &airings[0], State::Scheduled, &[(7, Some(3))]);
        series.owners[0].since = 1;
        let changes = unplaced(run(&[], &[], &[series.clone(), alone.clone()], &sources(1, 1)));
        assert_eq!(changes, [Change::Conflict { id: 11, conflict: true }]);
        // Though the series was asked for long before.
        alone.owners[0].since = 50;
        let changes = unplaced(run(&[], &[], &[series, alone], &sources(1, 1)));
        assert_eq!(changes, [Change::Conflict { id: 11, conflict: true }]);
        // No limit: everything fits; a conflict that fits again says so.
        let mut was = recording(12, &airings[0], State::Scheduled, &[(7, None)]);
        was.conflict = true;
        assert_eq!(unplaced(run(&[], &[], &[was], &sources(0, 0))), [Change::Conflict { id: 12, conflict: false }]);
    }

    #[test]
    fn a_copy_on_another_source_takes_what_the_first_cant() {
        let channels: HashMap<i64, Placement> =
            HashMap::from([(1, Placement { on: vec![(1, 1)] }), (2, Placement { on: vec![(2, 1), (12, 2)] })]);
        let airings = [airing(1, 600, "A"), airing(2, 600, "B")];
        let rules = [rule(1, 7, "A"), rule(2, 7, "B")];
        let srcs = sources(1, 1);
        let world = World {
            now: NOW,
            rules: &rules,
            airings: &airings,
            recordings: &[],
            channels: &channels,
            sources: &srcs,
            holding: &HashMap::new(),
        };
        assert_eq!(scheduled(&plan(&world)), [(1, 600, 7, false), (2, 600, 7, false)]);
    }

    #[test]
    fn no_more_than_eight_record_at_once() {
        let airings: Vec<Airing> = (0..10).map(|n| airing(n + 1, 600, &format!("S{n}"))).collect();
        let rules: Vec<Rule> = (0..10).map(|n| rule(n + 1, 7, &format!("S{n}"))).collect();
        let conflicts = scheduled(&run(&rules, &airings, &[], &sources(0, 0))).iter().filter(|s| s.3).count();
        assert_eq!(conflicts, 2);
    }

    #[test]
    fn a_moved_airing_is_followed_only_while_the_guide_has_programs_there() {
        let a = airing(1, 3600, "Show");
        let r = recording(5, &a, State::Scheduled, &[(7, Some(1))]);
        let later = airing(1, 5400, "Show");
        let changes = run(&[], &[airing(1, 3600, "Other"), later.clone()], std::slice::from_ref(&r), &sources(1, 1));
        assert_eq!(unplaced(changes), [Change::Move { id: 5, to: later.clone() }]);
        // Nothing there (a guide failed or stale): kept as it is.
        assert!(unplaced(run(&[], &[], std::slice::from_ref(&r), &sources(1, 1))).is_empty());
        // Too far: kept.
        let far = airing(1, 3600 + MOVED_WITHIN + 60, "Show");
        assert!(
            unplaced(run(&[], &[airing(1, 3600, "Other"), far], std::slice::from_ref(&r), &sources(1, 1))).is_empty()
        );
        // One asked for alone keeps its times.
        let alone = recording(5, &a, State::Scheduled, &[(7, None)]);
        assert!(unplaced(run(&[], &[airing(1, 3600, "Other"), later], &[alone], &sources(1, 1))).is_empty());
    }

    #[test]
    fn a_program_that_ends_at_another_time_now_is_recorded_to_its_new_end() {
        let a = airing(1, 3600, "Match");
        let ends = |state, owner: Option<i64>, by: i64| {
            let r = recording(5, &a, state, &[(7, owner)]);
            let now_ends = Airing { stop: a.stop + by, ..a.clone() };
            unplaced(run(&[], &[now_ends], &[r], &sources(1, 1)))
        };
        // A series' or one asked for alone, later or sooner.
        for owner in [None, Some(1)] {
            assert_eq!(ends(State::Scheduled, owner, 1800), [Change::Stop { id: 5, stop: a.stop + 1800 }]);
            assert_eq!(ends(State::Scheduled, owner, -600), [Change::Stop { id: 5, stop: a.stop - 600 }]);
        }
        // Under way: longer, never shorter.
        assert_eq!(ends(State::Recording, None, 1800), [Change::Stop { id: 5, stop: a.stop + 1800 }]);
        assert!(ends(State::Recording, None, -600).is_empty());
        assert!(ends(State::Scheduled, None, 0).is_empty());
        assert!(ends(State::Done, None, 1800).is_empty());
        // Another program at its time says nothing of it.
        let other = Airing { stop: a.stop + 1800, ..airing(1, 3600, "Other") };
        let r = recording(5, &a, State::Scheduled, &[(7, None)]);
        assert!(unplaced(run(&[], &[other], &[r], &sources(1, 1))).is_empty());
        // It is placed for as long as it is on now, its padding after it.
        let r = recording(5, &a, State::Scheduled, &[(7, None)]);
        let longer = Airing { stop: a.stop + 1800, ..a };
        assert_eq!(placed(&run(&[], &[longer], &[r], &sources(1, 1))), [(5, 1, (3540, 7380))]);
    }

    #[test]
    fn a_person_has_no_more_than_their_share_scheduled() {
        let airings: Vec<Airing> = (0..PER_USER as i64 + 5).map(|n| airing(1, 600 + n * 1800, "Daily")).collect();
        let changes = run(&[rule(1, 7, "Daily")], &airings, &[], &sources(0, 0));
        assert_eq!(scheduled(&changes).len(), PER_USER);
    }

    /// `(id, channel_id, window - NOW)` of each placement said.
    fn placed(changes: &[Change]) -> Vec<(i64, i64, (i64, i64))> {
        changes
            .iter()
            .filter_map(|c| match c {
                Change::Place { id, channel_id, window } => Some((*id, *channel_id, (window.0 - NOW, window.1 - NOW))),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn programs_back_to_back_on_one_connection_both_record_their_padding_trimmed() {
        // 20:00-20:30 on channel 1, then 20:30-21:00 on channel 2, one connection.
        let first = recording(1, &airing(1, 600, "A"), State::Scheduled, &[(7, None)]);
        let second = recording(2, &airing(2, 2400, "B"), State::Scheduled, &[(7, None)]);
        let changes = run(&[], &[], &[first, second], &sources(1, 1));
        assert!(!changes.iter().any(|c| matches!(c, Change::Conflict { conflict: true, .. })), "{changes:?}");
        // The first keeps its padding before, the second its padding after;
        // between them, neither takes the other's time.
        assert_eq!(placed(&changes), [(1, 1, (540, 2400)), (2, 2, (2400, 4380))]);
    }

    #[test]
    fn padding_on_the_same_channel_shares_its_tuner() {
        let first = recording(1, &airing(1, 600, "A"), State::Scheduled, &[(7, None)]);
        let second = recording(2, &airing(1, 2400, "B"), State::Scheduled, &[(7, None)]);
        let changes = run(&[], &[], &[first, second], &sources(1, 1));
        assert_eq!(placed(&changes), [(1, 1, (540, 2580)), (2, 1, (2340, 4380))]);
    }

    #[test]
    fn a_recording_is_placed_on_the_channel_the_plan_fitted_it_on() {
        // Channel 1 has a copy, 11, on source 2; channel 2 is on source 1
        // alone, one connection each. The one asked for first (on 2) needs
        // source 1, so the other records from the copy, though its own
        // source is free when it starts.
        let channels =
            HashMap::from([(1, Placement { on: vec![(1, 1), (11, 2)] }), (2, Placement { on: vec![(2, 1)] })]);
        let x = recording(1, &airing(2, 1800, "X"), State::Scheduled, &[(7, None)]);
        let mut y = recording(2, &Airing { stop: NOW + 3600, ..airing(1, 0, "Y") }, State::Scheduled, &[(7, None)]);
        y.owners[0].since = 9;
        let srcs = sources(1, 1);
        let holding = HashMap::new();
        let recordings = [x, y];
        let world = World {
            now: NOW - 600,
            rules: &[],
            airings: &[],
            recordings: &recordings,
            channels: &channels,
            sources: &srcs,
            holding: &holding,
        };
        let changes = plan(&world);
        assert_eq!(placed(&changes).iter().map(|(id, c, _)| (*id, *c)).collect::<Vec<_>>(), [(1, 2), (2, 11)]);
        // Under way on its own channel, it stays there, and the other gives way.
        let holding = HashMap::from([(2, 1)]);
        let mut under_way = recordings.clone();
        under_way[1].state = State::Recording;
        let changes = plan(&World { holding: &holding, recordings: &under_way, ..world });
        assert!(changes.contains(&Change::Conflict { id: 1, conflict: true }), "{changes:?}");
    }

    #[test]
    fn those_going_on_whose_channels_are_gone_take_their_places() {
        let mut recordings: Vec<Recording> = (1..=AT_ONCE as i64)
            .map(|id| recording(id, &airing(100 + id, 0, "Gone"), State::Recording, &[(7, None)]))
            .collect();
        recordings.push(recording(99, &airing(1, 600, "On"), State::Scheduled, &[(7, None)]));
        let world = World {
            now: NOW,
            rules: &[],
            airings: &[],
            recordings: &recordings,
            channels: &HashMap::from([(1, Placement { on: vec![(1, 1)] })]),
            sources: &sources(1, 0),
            holding: &recordings[..AT_ONCE].iter().map(|r| (r.id, 100 + r.id)).collect(),
        };
        let changes = plan(&world);
        assert!(changes.contains(&Change::Conflict { id: 99, conflict: true }), "{changes:?}");
        // Without a connection they take none.
        let changes = plan(&World { holding: &HashMap::new(), ..world });
        assert_eq!(placed(&changes).iter().map(|(id, ..)| *id).collect::<Vec<_>>(), [99]);
    }

    #[test]
    fn a_series_doesnt_join_another_programs_recording() {
        let alone = recording(1, &airing(1, 600, "Movie"), State::Scheduled, &[(7, None)]);
        let changes = run(&[rule(1, 8, "Show")], &[airing(1, 600, "Show")], &[alone], &sources(1, 1));
        assert!(scheduled(&changes).is_empty(), "{changes:?}");
    }

    #[test]
    fn a_shifted_guide_moves_each_episode_to_its_own_airing() {
        let ep = |start, key: &str| Airing { program_key: Some(key.into()), ..airing(1, start, "Show") };
        let a = recording(1, &ep(3600, "EP1"), State::Scheduled, &[(7, Some(1))]);
        let b = recording(2, &ep(5400, "EP2"), State::Scheduled, &[(7, Some(1))]);
        // Everything 30 minutes later.
        let airings = [airing(1, 3600, "Other"), ep(5400, "EP1"), ep(7200, "EP2")];
        let changes = run(&[rule(1, 7, "Show")], &airings, &[a, b], &sources(1, 1));
        let moves: Vec<(i64, i64, Option<String>)> = changes
            .iter()
            .filter_map(|c| match c {
                Change::Move { id, to } => Some((*id, to.start - NOW, to.program_key.clone())),
                _ => None,
            })
            .collect();
        // The second first: the first moves to the time it left.
        assert_eq!(moves, [(2, 7200, Some("EP2".into())), (1, 5400, Some("EP1".into()))]);
    }

    /// Season 1's episode `n` of `title`.
    fn numbered(channel_id: i64, start: i64, title: &str, n: i64) -> Airing {
        Airing { season: Some(1), episode: Some(n), ..airing(channel_id, start, title) }
    }

    #[test]
    fn an_episode_put_off_is_recorded_when_the_guide_has_it_now() {
        let friday = numbered(1, 3600, "Quiz", 5);
        let r = recording(5, &friday, State::Scheduled, &[(7, Some(1)), (8, None)]);
        let rules = [rule(1, 7, "Quiz")];
        let match_on = Airing { stop: NOW + 3600 + 7200, ..airing(1, 3000, "Match") };
        let day_after = numbered(1, 3600 + 86_400, "Quiz", 5);
        let changes = run(&rules, &[match_on.clone(), day_after.clone()], std::slice::from_ref(&r), &sources(4, 4));
        // The series takes it the day after; whoever asked for it alone keeps it.
        assert_eq!(scheduled(&changes), [(1, 3600 + 86_400, 7, false)]);
        assert!(changes.contains(&Change::LetGo { id: 5, user_id: 7 }), "{changes:?}");
        assert!(!changes.iter().any(|c| matches!(c, Change::LetGo { user_id: 8, .. })), "{changes:?}");
        // Not on again as far as the guide goes: kept as it is.
        assert!(unplaced(run(&rules, &[match_on], std::slice::from_ref(&r), &sources(4, 4))).is_empty());
        // Nothing in the guide at its time (it failed, or is stale): kept, and not recorded twice.
        assert!(unplaced(run(&rules, &[day_after], &[r], &sources(4, 4))).is_empty());
    }

    #[test]
    fn an_episode_of_a_channel_gone_or_hidden_is_recorded_from_another() {
        let a = numbered(1, 3600, "Quiz", 5);
        let mut gone = recording(5, &a, State::Scheduled, &[(7, Some(1))]);
        gone.channel_id = None;
        // Channel 30 isn't among those that can be recorded: hidden.
        let hidden = recording(5, &Airing { channel_id: 30, ..a.clone() }, State::Scheduled, &[(7, Some(1))]);
        for r in [gone, hidden] {
            let changes = run(&[rule(1, 7, "Quiz")], &[numbered(2, 3600, "Quiz", 5)], &[r], &sources(1, 1));
            assert_eq!(scheduled(&changes), [(2, 3600, 7, false)]);
            assert!(changes.contains(&Change::LetGo { id: 5, user_id: 7 }), "{changes:?}");
        }
        // An episode nothing tells apart, at the same time on a channel added again.
        let mut untold = recording(5, &airing(1, 3600, "Quiz"), State::Scheduled, &[(7, Some(1))]);
        untold.channel_id = None;
        let changes = run(&[rule(1, 7, "Quiz")], &[airing(2, 3600, "Quiz")], &[untold], &sources(1, 1));
        assert_eq!(scheduled(&changes), [(2, 3600, 7, false)]);
        assert!(changes.contains(&Change::LetGo { id: 5, user_id: 7 }), "{changes:?}");
    }

    #[test]
    fn what_the_guide_says_later_is_told_of_the_recording() {
        let tell = |subtitle: Option<&str>, episode: Option<i64>| Change::Tell {
            id: 5,
            subtitle: subtitle.map(str::to_owned),
            description: None,
            season: episode.map(|_| 1),
            episode,
            program_key: None,
        };
        let plain = recording(5, &airing(1, 3600, "Quiz"), State::Scheduled, &[(7, Some(1))]);
        let fifth = Airing { subtitle: Some("Five".into()), ..numbered(1, 3600, "Quiz", 5) };
        for state in [State::Scheduled, State::Recording] {
            let r = Recording { state, ..plain.clone() };
            let changes = unplaced(run(&[], std::slice::from_ref(&fifth), &[r], &sources(1, 1)));
            assert_eq!(changes, [tell(Some("Five"), Some(5))]);
        }
        // Known then as that episode: not recorded again at another time.
        let again = numbered(2, 90_000, "Quiz", 5);
        let changes = run(&[rule(1, 7, "Quiz")], &[fifth.clone(), again], &[plain], &sources(1, 1));
        assert!(scheduled(&changes).is_empty(), "{changes:?}");
        // Another episode at its time: that one, and its own at its next airing.
        let was = recording(5, &numbered(1, 3600, "Quiz", 4), State::Scheduled, &[(7, Some(1))]);
        let next = numbered(1, 90_000, "Quiz", 4);
        let changes = run(&[rule(1, 7, "Quiz")], &[fifth.clone(), next], &[was], &sources(1, 1));
        assert!(changes.contains(&tell(Some("Five"), Some(5))), "{changes:?}");
        assert_eq!(scheduled(&changes), [(1, 90_000, 7, false)]);
        // What the guide no longer says is kept, and one done keeps what it had.
        let had = recording(5, &fifth, State::Scheduled, &[(7, Some(1))]);
        assert!(unplaced(run(&[], &[airing(1, 3600, "Quiz")], &[had], &sources(1, 1))).is_empty());
        let done = recording(5, &airing(1, 3600, "Quiz"), State::Done, &[(7, Some(1))]);
        assert!(unplaced(run(&[], &[fifth], &[done], &sources(1, 1))).is_empty());
    }

    #[test]
    fn a_program_shifted_once_it_records_is_followed_to_its_end_and_not_recorded_twice() {
        let r = recording(5, &airing(1, -300, "Match"), State::Recording, &[(7, Some(1))]);
        let shifted = airing(1, 300, "Match");
        let changes = unplaced(run(&[rule(1, 7, "Match")], &[shifted], std::slice::from_ref(&r), &sources(1, 1)));
        assert_eq!(changes, [Change::Stop { id: 5, stop: NOW + 300 + 1800 }]);
        // The next one, right after it, is another airing.
        let after = [airing(1, -300, "Match"), airing(1, 1500, "Match")];
        let changes = unplaced(run(&[rule(1, 7, "Match")], &after, std::slice::from_ref(&r), &sources(1, 1)));
        assert_eq!(scheduled(&changes), [(1, 1500, 7, false)]);
        assert_eq!(changes.len(), 1, "{changes:?}");
        // Also when the guide no longer lists what started before now.
        let changes = unplaced(run(&[rule(1, 7, "Match")], &after[1..], &[r], &sources(1, 1)));
        assert_eq!(changes.len(), 1, "{changes:?}");
    }

    #[test]
    fn a_program_over_gives_its_padding_to_one_that_is_on() {
        // Over a minute ago, in its three minutes of padding.
        let over = recording(1, &airing(1, -1860, "A"), State::Recording, &[(7, None)]);
        // On since before that one ended.
        let on = recording(2, &airing(2, -900, "B"), State::Scheduled, &[(7, None)]);
        let changes = run(&[], &[], &[over.clone(), on], &sources(1, 1));
        assert!(!changes.iter().any(|c| matches!(c, Change::Conflict { .. })), "{changes:?}");
        assert_eq!(placed(&changes), [(1, 1, (-1920, 0)), (2, 2, (0, 1080))]);
        // Nothing else wanted: it keeps its padding.
        assert_eq!(placed(&run(&[], &[], &[over], &sources(1, 1))), [(1, 1, (-1920, 120))]);
    }

    #[test]
    fn a_whole_day_in_the_guide_holds_a_connection_twelve_hours() {
        let long = recording(1, &Airing { stop: NOW + 86_400, ..airing(1, 0, "24/7") }, State::Scheduled, &[(7, None)]);
        let later = recording(2, &airing(2, 13 * 3600, "Later"), State::Scheduled, &[(7, None)]);
        let changes = run(&[], &[], &[long, later], &sources(1, 1));
        assert!(!changes.iter().any(|c| matches!(c, Change::Conflict { conflict: true, .. })), "{changes:?}");
    }
}
