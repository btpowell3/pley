//! The converter: takes the film's access units in decoding order and gives those of the two-layer
//! stream.

use crate::compose::Weights;
use crate::film::{Coded, Held, Layer};
use crate::form::{ADDED, Form};
use crate::nal;
use crate::params::{References, Refused, Sequence};
use crate::rpu::Rpu;
use crate::sei;
use crate::slice::{Added, write_added};

/// How far a shown picture's number is from that of the hidden one it is made of. Half of what the
/// distance between two pictures may be, so that neither the hidden pictures around it nor the shown
/// ones come near.
const AHEAD: i64 = 1 << 14;
/// How far the numbers of two pictures that the TV holds may be apart, so that a shown one, further
/// ahead, stays within that distance of all of them.
const APART: i64 = AHEAD / 2;
/// How many grey units come before the film's first picture, there and after each jump. LG's decoder
/// takes some before it works steadily.
const RUN_IN: i64 = 40;
/// Numbers left free before a picture whose own number says nothing about those before it, for
/// pictures that follow it in the stream and are shown before it.
const LEAD: i64 = 64;

/// The video decoder of an LG TV.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoder {
    /// That of webOS 26, and of the G4 and G5 on webOS 25. Its firmware (`/lib/firmware/vdec.bin`)
    /// contains the name `vx_codec`.
    New,
    /// That of webOS 25 and earlier on other TVs. It needs another form of the stream, which isn't
    /// supported.
    Old,
}

/// How a film is converted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub decoder: Decoder,
    /// Frames per second as a fraction, such as 24000/1001. The TV sets its picture's rate by it.
    pub rate: (u32, u32),
    /// Tells the decoder where the enhancement layer's samples are: half a line of the finished
    /// picture lower than scalable HEVC takes for granted. See the crate's documentation.
    pub place_enhancement: bool,
}

impl Settings {
    pub fn new(decoder: Decoder, rate: (u32, u32)) -> Self {
        Self { decoder, rate, place_enhancement: false }
    }
}

/// Why a film doesn't become two layers. It plays as profile 8.1 instead ([`crate::Plain`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// There is no full enhancement layer: none at all, or a minimal one, which adds nothing.
    NotFel,
    /// Something in the stream, or the TV's decoder, isn't supported.
    Unsupported(&'static str),
}

impl From<Refused> for Refusal {
    fn from(reason: Refused) -> Self {
        Self::Unsupported(reason)
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFel => write!(f, "no full enhancement layer"),
            Self::Unsupported(reason) => write!(f, "not supported: {reason}"),
        }
    }
}

impl std::error::Error for Refusal {}

/// An access unit of the two-layer stream, to be given to the TV's decoder in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Annex B: NAL units after start codes.
    pub data: Vec<u8>,
    /// When the picture shows. A hidden unit has the time of the next one that shows, so that times
    /// never go back.
    pub pts_ns: i64,
    /// The unit has a picture to show, and that picture's metadata.
    pub shown: bool,
    /// Decoding can start here.
    pub keyframe: bool,
}

/// What became of the film's frames so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Frames shown.
    pub shown: u64,
    /// Those of them that have what the enhancement layer adds.
    pub enhanced: u64,
    /// Frames left out: damaged, before the first keyframe, or in need of pictures from before a jump.
    pub dropped: u64,
}

/// A frame whose layers the TV has, and that isn't shown yet.
struct Waiting {
    order: i64,
    pts_ns: i64,
    /// No other frame comes between it and those before it.
    next: bool,
    weights: Weights,
    enhanced: bool,
    metadata: Vec<u8>,
}

/// The parts of one of the film's access units.
#[derive(Default)]
struct Parts<'a> {
    base: Vec<&'a [u8]>,
    enhancement: Vec<&'a [u8]>,
    messages: Vec<&'a [u8]>,
    metadata: Option<&'a [u8]>,
    /// The film ends here, or goes on without referring back.
    ends: bool,
}

/// Makes a two-layer stream of a profile 7 film with a full enhancement layer.
pub struct Converter {
    settings: Settings,
    form: Form,
    base: Layer,
    enhancement: Layer,
    /// The metadata of the frame before, whose curves the next may repeat.
    metadata: Option<Rpu>,
    /// The last metadata there was, for a frame that has none: the TV needs some with every picture.
    last_metadata: Rpu,
    /// Mastering display and light level, from the last keyframe that had them.
    light: Vec<Vec<u8>>,
    waiting: Vec<Waiting>,
    /// Hidden units that wait for the time of the next shown one.
    hidden: Vec<Unit>,
    /// The highest number a frame has, of those that count together.
    highest: i64,
    /// The number and time of the last frame shown.
    last_shown: Option<(i64, i64)>,
    /// The next picture is the TV's first, there or after a jump.
    fresh: bool,
    /// The TV's decoder still thinks it is where it was before a jump.
    jumped: bool,
    /// Frames that depend on those before the last keyframe can't be decoded.
    without_earlier: bool,
    counts: Counts,
}

impl Converter {
    /// Looks at the start of a film. `base_sets` and `enhancement_sets` are the parameter sets from
    /// the container (`hvcC` and `hvcE`), `first` the first access units: one is enough, but more tell
    /// better whether the enhancement layer is a full one.
    pub fn new<'a>(
        settings: Settings,
        base_sets: impl IntoIterator<Item = &'a [u8]>,
        enhancement_sets: impl IntoIterator<Item = &'a [u8]>,
        first: impl IntoIterator<Item = &'a [u8]>,
    ) -> Result<Self, Refusal> {
        if settings.rate.0 == 0 || settings.rate.1 == 0 {
            return Err(Refusal::Unsupported("no frame rate"));
        }
        let (mut base, mut enhancement) = (Layer::new(1), Layer::new(0));
        for unit in base_sets {
            base.learn(unit)?;
        }
        for unit in enhancement_sets {
            enhancement.learn(unit)?;
        }
        let (mut full, mut last, mut starts) = (false, None, (None, None));
        for unit in first {
            match nal::kind(unit) {
                Some(nal::ENHANCEMENT) if unit.len() > 4 => {
                    let unit = &unit[2..];
                    enhancement.learn(unit)?;
                    if nal::kind(unit).is_some_and(nal::is_picture) {
                        starts.1.get_or_insert(unit);
                    }
                }
                Some(nal::RPU) => {
                    let metadata = Rpu::read(unit, last.as_ref());
                    full |= metadata.as_ref().is_some_and(|rpu| rpu.mapping.residual.is_some() && !rpu.is_minimal());
                    last = metadata.or(last);
                }
                Some(kind) => {
                    base.learn(unit)?;
                    if nal::is_picture(kind) {
                        starts.0.get_or_insert(unit);
                    }
                }
                None => {}
            }
        }
        let (Some(base_start), Some(enhancement_start), Some(last_metadata), true) = (starts.0, starts.1, last, full)
        else {
            return Err(Refusal::NotFel);
        };
        if settings.decoder == Decoder::Old {
            return Err(Refusal::Unsupported("this TV's video decoder"));
        }
        let missing = Refusal::Unsupported("missing or damaged parameter sets");
        let base_sequence = base.sequence_of(base_start).ok_or(missing)??;
        let enhancement_sequence = enhancement.sequence_of(enhancement_start).ok_or(missing)??;
        let form = Self::form(&settings, base_sequence, enhancement_sequence)?;
        Ok(Self {
            settings,
            form,
            base,
            enhancement,
            metadata: None,
            last_metadata,
            light: Vec::new(),
            waiting: Vec::new(),
            hidden: Vec::new(),
            highest: 0,
            last_shown: None,
            fresh: true,
            jumped: false,
            without_earlier: true,
            counts: Counts::default(),
        })
    }

    fn form(settings: &Settings, base: Sequence, enhancement: Sequence) -> Result<Form, Refused> {
        // Half a line of the finished picture is a quarter of the enhancement layer's: four sixteenths,
        // given in halves of them.
        let down = settings.place_enhancement.then_some([8, 8]);
        Form::new(base, enhancement, settings.rate, down)
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Takes the film's next access unit, NAL units without start codes, and appends what the TV gets
    /// next. That may be nothing: frames go out in the order they show in. An error means that the
    /// film changed into something that isn't supported; what came before is still good.
    pub fn push<'a>(
        &mut self,
        access_unit: impl IntoIterator<Item = &'a [u8]>,
        pts_ns: i64,
        out: &mut Vec<Unit>,
    ) -> Result<(), Refusal> {
        let parts = self.sort(access_unit)?;
        // The metadata is read even when the frame is lost, since the next may repeat its curves.
        if let Some(metadata) = parts.metadata.and_then(|unit| Rpu::read(unit, self.metadata.as_ref())) {
            self.last_metadata.clone_from(&metadata);
            self.metadata = Some(metadata);
        }
        if !parts.base.is_empty() && !self.add_frame(&parts, pts_ns, out)? {
            self.counts.dropped += 1;
        }
        if parts.ends {
            self.base.going = false;
            self.enhancement.going = false;
        }
        Ok(())
    }

    /// Gives out the frames that still wait, at the end of the film.
    pub fn flush(&mut self, out: &mut Vec<Unit>) {
        self.show_all(out);
    }

    /// Forgets the frames that wait, before the film goes on from another place. The player has to
    /// empty the TV's pipeline too.
    pub fn reset_for_seek(&mut self) {
        self.waiting.clear();
        self.hidden.clear();
        self.metadata = None;
        self.last_shown = None;
        self.start_over();
    }

    /// The next frame is the first of a stream of its own.
    fn start_over(&mut self) {
        for layer in [&mut self.base, &mut self.enhancement] {
            layer.going = false;
            layer.held.clear();
        }
        self.jumped |= !self.fresh;
        self.fresh = true;
    }

    /// Splits an access unit, and takes in its parameter sets.
    fn sort<'a>(&mut self, access_unit: impl IntoIterator<Item = &'a [u8]>) -> Result<Parts<'a>, Refusal> {
        let mut parts = Parts::default();
        for unit in access_unit {
            let Some(kind) = nal::kind(unit).filter(|_| nal::layer(unit) == Some(0)) else { continue };
            match kind {
                nal::ENHANCEMENT => {
                    let unit = &unit[2..];
                    if nal::kind(unit).is_some_and(nal::is_picture) {
                        parts.enhancement.push(unit);
                    } else {
                        self.enhancement.learn(unit)?;
                    }
                }
                nal::RPU => parts.metadata = Some(unit),
                nal::PREFIX_SEI => parts.messages.push(unit),
                nal::END_OF_SEQUENCE | nal::END_OF_STREAM => parts.ends = true,
                kind if nal::is_picture(kind) => parts.base.push(unit),
                _ => self.base.learn(unit)?,
            }
        }
        Ok(parts)
    }

    /// Adds a frame. Returns false when it can't be decoded.
    fn add_frame(&mut self, parts: &Parts, pts_ns: i64, out: &mut Vec<Unit>) -> Result<bool, Refusal> {
        let Some(kind) = nal::kind(parts.base[0]) else { return Ok(false) };
        let start = nal::is_start(kind);
        if start && !self.follow_change(parts, out)? {
            return Ok(false);
        }
        if !(start || self.base.going) || (self.without_earlier && matches!(kind, nal::RASL_N | nal::RASL_R)) {
            return Ok(false);
        }
        let Some(base) = self.base.read(&parts.base, &self.form.base) else {
            // Later pictures may refer to this one.
            self.base.going = false;
            return Ok(false);
        };
        // The film counts anew from here.
        let anew = start && (kind != nal::CRA || !self.base.going);
        if anew {
            self.show_all(out);
        }
        if start {
            let light = parts.messages.iter().filter_map(|unit| sei::light(unit)).collect::<Vec<_>>();
            if !light.is_empty() {
                self.light = light;
            }
        }
        if std::mem::take(&mut self.fresh) {
            self.run_in();
        }
        let enhancement = self.read_enhancement(parts);
        let whole = kind == nal::IDR_N_LP && enhancement.as_ref().is_some_and(|picture| picture.kind == kind);
        let order = if whole {
            self.begin_whole()
        } else if anew {
            self.number_anew(enhancement.as_ref())
        } else {
            base.order + self.base.shift
        };
        if anew {
            self.base.shift = order - base.order;
            self.base.going = true;
        }
        if start {
            self.without_earlier = anew && !nal::is_idr(kind);
        }
        // Only damaged pictures are far from the others, or before the keyframe at 0.
        let near = (whole || order > 0) && (order - self.highest).abs() < APART / 2;
        let taken = self.base.held.iter().chain(&self.enhancement.held).any(|held| held.order == order);
        if !near || taken || !(start || self.base.has(order, &base.references)) {
            self.base.going = false;
            return Ok(false);
        }
        let enhancement = enhancement.filter(|picture| self.belongs(picture, order));
        // Without a picture, later ones of that layer lack what they refer to.
        self.enhancement.going &= !parts.enhancement.is_empty();
        self.highest = self.highest.max(order);
        let enhancement = match self.make_room(order, &base, enhancement.as_ref(), out) {
            (false, _) => {
                self.base.going = false;
                return Ok(false);
            }
            (true, false) => {
                self.enhancement.going = false;
                self.enhancement.keep_one();
                None
            }
            (true, true) => enhancement,
        };
        // A frame whose place has passed is only there for others.
        let late = self.last_shown.is_some_and(|(shown, _)| shown >= order);
        self.hide(&base, enhancement.as_ref(), order, whole, !late);
        if !late {
            self.wait(order, pts_ns, kind == nal::IDR_N_LP, enhancement.is_some());
            self.show_ready(out);
        } else if let Some((_, pts_ns)) = self.last_shown.filter(|_| self.waiting.is_empty()) {
            // Nothing says when the next one shows, and a damaged film may go on like this.
            out.extend(self.hidden.drain(..).map(|unit| Unit { pts_ns, ..unit }));
        }
        Ok(!late)
    }

    /// Before a keyframe: when its parameters aren't those the two-layer stream was made for, starts
    /// another one. Returns false when the parameters are missing or damaged.
    fn follow_change(&mut self, parts: &Parts, out: &mut Vec<Unit>) -> Result<bool, Refusal> {
        let Some(base) = self.base.sequence_of(parts.base[0]) else {
            self.base.going = false;
            return Ok(false);
        };
        let base = base?;
        let first = parts.enhancement.first().filter(|unit| nal::kind(unit).is_some_and(nal::is_start));
        let enhancement = match first.and_then(|unit| self.enhancement.sequence_of(unit)) {
            Some(sequence) => sequence?,
            None => self.form.enhancement.clone(),
        };
        if base != self.form.base || enhancement != self.form.enhancement {
            self.show_all(out);
            self.form = Self::form(&self.settings, base, enhancement)?;
            self.start_over();
        }
        Ok(true)
    }

    /// The enhancement layer's picture, when it can be read and its sequence is the one that is set up.
    fn read_enhancement<'a>(&mut self, parts: &Parts<'a>) -> Option<Coded<'a>> {
        let first = parts.enhancement.first()?;
        let start = nal::is_start(nal::kind(first)?);
        let known = !start
            || matches!(self.enhancement.sequence_of(first), Some(Ok(sequence)) if sequence == self.form.enhancement);
        if !(known && (start || self.enhancement.going)) {
            return None;
        }
        self.enhancement.read(&parts.enhancement, &self.form.enhancement)
    }

    /// Both layers start at a picture nothing refers across: so does the two-layer stream.
    fn begin_whole(&mut self) -> i64 {
        self.base.held.clear();
        self.enhancement.held.clear();
        self.highest = 0;
        if let Some((order, _)) = &mut self.last_shown {
            *order = i64::MIN / 2;
        }
        0
    }

    /// The number of a base layer's picture that starts a count of its own while the stream goes on.
    fn number_anew(&self, enhancement: Option<&Coded>) -> i64 {
        // The enhancement layer's picture is of the same frame. When that layer goes on, it knows.
        enhancement
            .filter(|picture| !nal::is_start(picture.kind))
            .map(|picture| picture.order + self.enhancement.shift)
            .filter(|order| *order > self.highest)
            .unwrap_or(self.highest + 1 + LEAD)
    }

    /// Whether the enhancement layer's picture is that of the frame `order`, and can be decoded. When
    /// not, that layer is left out until its next keyframe.
    fn belongs(&mut self, picture: &Coded, order: i64) -> bool {
        if nal::is_start(picture.kind) {
            self.enhancement.shift = order - picture.order;
            self.enhancement.going = true;
        }
        let belongs =
            picture.order + self.enhancement.shift == order && self.enhancement.has(order, &picture.references);
        // Only such a picture can lack references without anything else missing.
        self.enhancement.going &= belongs || matches!(picture.kind, nal::RASL_N | nal::RASL_R);
        belongs
    }

    /// Tells both layers what the next picture refers to, and shows frames until the TV has room for
    /// it and for the picture made of it. Returns whether each layer has that room.
    fn make_room(
        &mut self,
        order: i64,
        base: &Coded,
        enhancement: Option<&Coded>,
        out: &mut Vec<Unit>,
    ) -> (bool, bool) {
        loop {
            self.base.refer(order, &base.references);
            match enhancement {
                Some(picture) => drop(self.enhancement.refer(order, &picture.references)),
                None if self.enhancement.going => {}
                None => self.enhancement.keep_one(),
            }
            let room = |layer: &Layer, buffers: u32| {
                let near = layer.held.iter().all(|held| (held.order - order).abs() < APART);
                near && layer.held.len() + 2 <= buffers as usize
            };
            let [lower, upper] = self.form.buffers;
            let rooms = (room(&self.base, upper), room(&self.enhancement, lower));
            if rooms == (true, true) || self.waiting.is_empty() {
                return rooms;
            }
            self.show_first(out);
        }
    }

    /// Writes the hidden unit: the film's pictures of both layers, or a copy of an earlier one where
    /// the enhancement layer's is missing.
    fn hide(&mut self, base: &Coded, enhancement: Option<&Coded>, order: i64, whole: bool, waits: bool) {
        let start = nal::is_start(base.kind);
        let bytes = base.slices.iter().chain(enhancement.iter().flat_map(|picture| &picture.slices));
        let mut data = Vec::with_capacity(bytes.map(|(unit, _)| unit.len() + 64).sum::<usize>() + 1024);
        self.begin(&mut data, start);
        self.enhancement.parameters_out(&self.form.enhancement, start).for_each(|unit| nal::append(&mut data, unit));
        self.base.parameters_out(&self.form.base, start).for_each(|unit| nal::append(&mut data, unit));
        if start {
            self.light.iter().for_each(|unit| nal::append(&mut data, unit));
        }
        if let Some(picture) = enhancement {
            self.enhancement.write(picture, order, whole, &self.form.enhancement, &mut data);
        } else if let Some(one) = self.enhancement.held.last().map(|held| held.order) {
            let references = self.enhancement.refer_to_one(order, one);
            self.add_copy(order, &references, &mut data);
        }
        self.base.write(base, order, whole, &self.form.base, &mut data);
        let needed = enhancement.map_or(!self.enhancement.going, |picture| !picture.last) || !waits;
        // The lower layer always holds something to copy.
        let needed = needed || self.enhancement.held.is_empty();
        let genuine = enhancement.is_some();
        self.enhancement.held.push(Held { order, needed, waiting: waits, genuine });
        self.base.held.push(Held { order, needed: !base.last, waiting: waits, genuine: true });
        self.hidden.push(Unit { data, pts_ns: 0, shown: false, keyframe: whole });
    }

    /// Starts an access unit, with the stream's own parameter sets at the film's keyframes.
    fn begin(&self, data: &mut Vec<u8>, with_sets: bool) {
        nal::begin(data, nal::DELIMITER, 0);
        // Any kind of slice may follow.
        data.push(0x50);
        if with_sets {
            self.form.sets.iter().for_each(|unit| nal::append(data, unit));
        }
    }

    fn add_copy(&self, order: i64, references: &References, data: &mut Vec<u8>) {
        let picture = (0, ADDED[0], order as u32);
        write_added(&Added::Copy(references), picture, &self.form.enhancement, &self.form.copy[0], data);
    }

    fn add_made(&self, order: i64, references: &References, weights: &Weights, shown: bool, data: &mut Vec<u8>) {
        let picture = (1, ADDED[1], order as u32);
        write_added(&Added::Made { references, weights, shown }, picture, &self.form.base, &self.form.copy[1], data);
    }

    /// Writes the grey units before the film's first.
    fn run_in(&mut self) {
        for order in 0..RUN_IN {
            let mut data = Vec::with_capacity(2048);
            if order == 0 {
                if std::mem::take(&mut self.jumped) {
                    nal::begin(&mut data, nal::END_OF_SEQUENCE, 0);
                    nal::begin(&mut data, nal::END_OF_SEQUENCE, 1);
                }
                self.begin(&mut data, true);
                self.light.iter().for_each(|unit| nal::append(&mut data, unit));
                for (layer, grey) in self.form.grey.iter().enumerate() {
                    let picture = (layer as u8, ADDED[layer], 0);
                    write_added(&Added::Grey, picture, self.form.sequence(layer), grey, &mut data);
                }
            } else {
                self.begin(&mut data, false);
                let references = self.base.refer_to_one(order, order - 1);
                self.add_copy(order, &references, &mut data);
                self.add_made(order, &references, &Weights::base(), false, &mut data);
            }
            for layer in [&mut self.base, &mut self.enhancement] {
                layer.held = vec![Held { order, needed: true, waiting: false, genuine: false }];
            }
            self.hidden.push(Unit { data, pts_ns: 0, shown: false, keyframe: order == 0 });
        }
        self.highest = RUN_IN - 1;
    }

    /// Lines a frame up to be shown, with the metadata that goes with how it is made.
    fn wait(&mut self, order: i64, pts_ns: i64, next: bool, both: bool) {
        let mut metadata = self.last_metadata.clone();
        let weights = if both { Weights::both(&metadata) } else { None };
        let enhanced = weights.is_some();
        // The curves stay for a frame without its enhancement too: bent by them, the base layer alone
        // is closer to the finished picture, and the colors don't jump.
        metadata.become_81();
        let weights = weights.unwrap_or_else(Weights::base);
        self.waiting.push(Waiting { order, pts_ns, next, weights, enhanced, metadata: metadata.write() });
    }

    /// Shows the frames that no other can come before any more.
    fn show_ready(&mut self, out: &mut Vec<Unit>) {
        while let Some(first) = self.waiting.iter().min_by_key(|frame| frame.order) {
            let follows = self.last_shown.is_some_and(|(order, pts_ns)| {
                // In number or in time: no more than a frame and a half later.
                let (time, frame) = (i128::from(first.pts_ns) - i128::from(pts_ns), self.settings.rate);
                let close = time > 0 && 2 * time * i128::from(frame.0) <= 3_000_000_000 * i128::from(frame.1);
                first.order == order + 1 || close
            });
            let enough = self.waiting.len() > self.form.base.reorder as usize;
            if !(first.next || follows || enough) {
                break;
            }
            self.show_first(out);
        }
    }

    fn show_all(&mut self, out: &mut Vec<Unit>) {
        while !self.waiting.is_empty() {
            self.show_first(out);
        }
    }

    /// Writes the shown unit of the first frame that waits: the made picture, and what the lower layer
    /// needs for it, a copy of its picture of that frame.
    fn show_first(&mut self, out: &mut Vec<Unit>) {
        let Some(index) = (0..self.waiting.len()).min_by_key(|index| self.waiting[*index].order) else { return };
        let frame = self.waiting.swap_remove(index);
        let order = frame.order + AHEAD;
        let mut data = Vec::with_capacity(2048);
        self.begin(&mut data, false);
        self.add_copy(order, &self.enhancement.refer_to_one(order, frame.order), &mut data);
        self.add_made(order, &self.base.refer_to_one(order, frame.order), &frame.weights, true, &mut data);
        nal::append(&mut data, &frame.metadata);
        self.base.shown(frame.order);
        self.enhancement.shown(frame.order);
        self.last_shown = Some((frame.order, frame.pts_ns));
        self.counts.shown += 1;
        self.counts.enhanced += u64::from(frame.enhanced);
        out.extend(self.hidden.drain(..).map(|unit| Unit { pts_ns: frame.pts_ns, ..unit }));
        out.push(Unit { data, pts_ns: frame.pts_ns, shown: true, keyframe: false });
    }
}
