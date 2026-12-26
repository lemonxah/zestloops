use std::path::PathBuf;
use std::sync::Arc;

use iced::{Point, Size, keyboard, window};
use zest_host_ipc::PluginKey;
use zestloops_audio::{Format, Route};
use zestloops_dsp::Sample;
use zestloops_engine::{PluginOwner, StretchKey};
use zestloops_model::note_tools::{NoteTool, Property, Scale};
use zestloops_model::{
    AutomationId, ChannelId, Clip, ClipId, ClipSource, LaneId, Meter, ModulatorId, Note, ParamTarget, PatternId, Project,
    SampleId, SlotId, Source, Tick, TrackId, TrackSource, Wire,
};

use crate::automate::{Form, Goal};
use crate::browser::Tab;
use crate::patch_view::Pick;
use crate::record::{AtEnd, Begins};
use crate::samples::Loaded;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Dock {
    Rack,
    Notes,
    Mixer,
    Device,
    Motion,
    Analysis,
}

impl Dock {
    pub const ALL: [Self; 6] = [Self::Rack, Self::Notes, Self::Mixer, Self::Device, Self::Motion, Self::Analysis];

    pub fn name(self) -> &'static str {
        match self {
            Self::Rack => "Rack",
            Self::Notes => "Notes",
            Self::Mixer => "Mixer",
            Self::Device => "Device",
            Self::Motion => "Motion",
            Self::Analysis => "Analysis",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Draw,
    Select,
    Hand,
    Cut,
    Slip,
    Launch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snap {
    Off,
    QuarterStep,
    ThirdStep,
    HalfStep,
    Step,
    ThirdBeat,
    HalfBeat,
    Beat,
    Bar,
    Edges,
}

impl Snap {
    pub const ALL: [Self; 10] = [
        Self::Off,
        Self::QuarterStep,
        Self::ThirdStep,
        Self::HalfStep,
        Self::Step,
        Self::ThirdBeat,
        Self::HalfBeat,
        Self::Beat,
        Self::Bar,
        Self::Edges,
    ];

    pub fn ticks(self, meter: Meter) -> Tick {
        match self {
            Self::Off => 1,
            Self::QuarterStep => 60,
            Self::ThirdStep => 80,
            Self::HalfStep => 120,
            Self::Step | Self::Edges => 240,
            Self::ThirdBeat => 320,
            Self::HalfBeat => 480,
            Self::Beat => meter.ticks_per_beat(),
            Self::Bar => meter.ticks_per_bar(),
        }
    }
}

impl std::fmt::Display for Snap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Off => "No snap",
            Self::QuarterStep => "1/4 step",
            Self::ThirdStep => "1/3 step",
            Self::HalfStep => "1/2 step",
            Self::Step => "Step",
            Self::ThirdBeat => "1/3 beat",
            Self::HalfBeat => "1/2 beat",
            Self::Beat => "Beat",
            Self::Bar => "Bar",
            Self::Edges => "Edges",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chord {
    Single,
    Major,
    Minor,
    Seventh,
    MinorSeventh,
    MajorSeventh,
    Fourth,
    Power,
}

impl Chord {
    pub const ALL: [Self; 8] = [
        Self::Single,
        Self::Major,
        Self::Minor,
        Self::Seventh,
        Self::MinorSeventh,
        Self::MajorSeventh,
        Self::Fourth,
        Self::Power,
    ];

    pub fn keys(self) -> &'static [u8] {
        match self {
            Self::Single => &[0],
            Self::Major => &[0, 4, 7],
            Self::Minor => &[0, 3, 7],
            Self::Seventh => &[0, 4, 7, 10],
            Self::MinorSeventh => &[0, 3, 7, 10],
            Self::MajorSeventh => &[0, 4, 7, 11],
            Self::Fourth => &[0, 5, 7],
            Self::Power => &[0, 7, 12],
        }
    }
}

impl std::fmt::Display for Chord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Single => "One note",
            Self::Major => "Major",
            Self::Minor => "Minor",
            Self::Seventh => "7th",
            Self::MinorSeventh => "Minor 7th",
            Self::MajorSeventh => "Major 7th",
            Self::Fourth => "Sus 4",
            Self::Power => "Power",
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum NotesAct {
    Put(Vec<(Note, bool)>),
    Done,
    Audition(Option<u8>),
    Scroll { ticks: f64, keys: f32 },
    Look { from: f64, top: f32 },
    ScrollTo(f64),
    Zoom { factor: f32, tick: f64 },
    Snap(Snap),
    Tool(Tool),
    Chord(Chord),
    Ghosts,
    Effects,
    Length(Tick),
    Quantise,
    Transpose(i32),
    SelectAll,
    Delete,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Humanise,
    Root(u8),
    Scale(Scale),
    Apply(NoteTool),
    NextProperty,
    Property(Property),
    Switch(ChannelId, Vec<(Note, bool)>),
    Progression(&'static str),
    Slide,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SongAct {
    Add { lane: LaneId, start: Tick },
    AddMany { lane: LaneId, start: Tick, count: u32 },
    Change(Vec<Clip>),
    Done,
    Remove(ClipId),
    RemoveMany(Vec<ClipId>),
    Split(ClipId, Tick),
    Select(Vec<ClipId>),
    Pick(ClipId, Vec<ClipId>),
    Scroll { ticks: f64, lanes: f32 },
    Look { from: f64, top: f32 },
    ScrollTo(f64),
    ToPlayhead,
    Zoom { factor: f32, tick: f64 },
    Seek(f64),
    Loop(Option<(Tick, Tick)>),
    Points(AutomationId, Vec<zestloops_model::Point>),
    Snap(Snap),
    Tool(Tool),
    Brush(ClipSource),
    MuteLane(LaneId),
    Open(ClipId),
    Menu(ClipId, Point),
    LaneMenu(LaneId, Point),
    AddMenu(LaneId, Tick, Point),
    MarkerMenu(Tick, Point),
    AddMarker,
    RemoveMarker(Tick),
    SelectAll,
    Delete,
    Duplicate,
    ToggleMute(ClipId),
    HearTake(ClipId),
    MakeUnique(ClipId),
    MakeSelectedUnique,
    RulerMenu(Tick, Point),
    MarkerAt(Tick),
    MeterAt(Tick, Option<Meter>),
    Crossfade,
    LockLane(LaneId),
    NestLane(LaneId),
    FoldLane(LaneId),
    MoveLane(LaneId, i32),
    LaneHeight(f32),
    AddArrangement(bool),
    Arrangement(String),
    RemoveArrangement,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatchAct {
    Pick(Pick),
    Menu(Pick, Point),
    Move(u32, (f32, f32)),
    Done,
    Connect(Wire),
    Cut(Wire),
    Add(DeviceChoice, bool),
    Copy,
    Loosen,
    Remove,
    Tidy,
}

#[derive(Debug, Clone)]
pub enum ScriptAct {
    Open,
    New,
    Choose(String, bool),
    Edit(iced::widget::text_editor::Action),
    Name(String),
    Value(String, f64),
    Run,
    Done(crate::script::Outcome),
    Save,
    Remove(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Popup {
    File,
    Param(ParamTarget),
    Channel(ChannelId),
    CutGroup(ChannelId),
    PlayAlso(ChannelId),
    Outs(ChannelId),
    OutTo(ChannelId, u8),
    Track(TrackId),
    Slot(SlotId),
    Clip(ClipId),
    Lane(LaneId),
    Pattern,
    AddInstrument,
    ReplaceInstrument(ChannelId),
    AddEffect(TrackId),
    AddChannelEffect(ChannelId),
    AddPatternEffect(PatternId),
    AddToSong(Option<(LaneId, Tick)>),
    Automate(Goal),
    AddRoute(TrackId),
    NoteTools,
    NoteProperty(bool),
    Progressions,
    Tags(String, String),
    Presets(PluginOwner),
    AddPart(bool),
    Patch,
    Marker(Tick),
    Ruler(Tick),
    Arrangement,
    Fill(ChannelId),
    Group(ChannelId),
    History,
    Templates,
    Versions,
    TrackPresets(TrackId),
    TrackSource(TrackId),
    InsertEnd(SlotId, bool),
    Load,
    ZestBay,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Naming {
    Channel(ChannelId),
    Track(TrackId),
    Pattern(PatternId),
    Transpose(PatternId),
    Lane(LaneId),
    Preset(PluginOwner),
    Marker(Tick),
    Arrangement,
    Group(ChannelId),
    TrackPreset(TrackId),
    Template,
    Tag(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum PresetChoice {
    Factory(usize),
    Own(String),
    Bay(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum After {
    Band,
    Close,
    New,
    From(PathBuf),
    Open(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeviceChoice {
    BuiltIn(&'static str),
    Plugin(PluginKey),
    Patch(bool),
    Pads,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BrowserAct {
    Tab(Tab),
    Search(String),
    Toggle(PathBuf),
    ToggleGroup(String),
    Preview(PathBuf),
    AddSample(PathBuf),
    ReplaceSample(PathBuf),
    Favourite(String),
    Tag(String, String),
    ShowTag(Option<String>),
    PlaceSample(PathBuf),
    AddInstrument(DeviceChoice),
    AddEffect(DeviceChoice),
    AddFolder,
    RemoveFolder(PathBuf),
    Rescan,
    StopPreview,
    InTempo,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LaunchAct {
    Clip(ClipId),
    Scene(Tick),
    StopLane(LaneId),
    Snap(Snap),
    Keep,
    Pads,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Wave,
    Pitch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Replace,
    Song,
    Channel,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditorAct {
    Open(SampleId),
    Page(Page),
    Look(f64, f64),
    Select(usize, usize),
    Change(zestloops_dsp::trim::Change),
    Gain(f32),
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Play,
    Played(std::sync::Arc<zestloops_dsp::Sample>),
    Stop,
    Found(zestloops_dsp::voice::Tune),
    Tune(usize, Option<f32>),
    Steady(f32),
    FitScale,
    Apply,
    Split(bool),
    Parted(std::sync::Arc<zestloops_dsp::Sample>),
    WriteNotes,
    Keep(Keep),
    Kept(Keep, Result<PathBuf, String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MotionAct {
    Add(ParamTarget),
    Remove(ModulatorId),
    Toggle(ModulatorId),
    Source(ModulatorId, Source),
    Points(AutomationId, Vec<zestloops_model::Point>),
    Done,
    AddMove(ParamTarget),
    Put(Goal, ParamTarget),
    Form(AutomationId, Form),
    Low(AutomationId, f32),
    High(AutomationId, f32),
    RemoveMove(AutomationId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Song,
    Loop,
    Pattern,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    AsMixed,
    Peak,
    Loudness(i32),
}

impl Level {
    pub const ALL: [Self; 6] =
        [Self::AsMixed, Self::Peak, Self::Loudness(-9), Self::Loudness(-14), Self::Loudness(-16), Self::Loudness(-23)];
}

impl std::fmt::Display for Level {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AsMixed => f.write_str("As mixed"),
            Self::Peak => f.write_str("Highest peak at -1 dB"),
            Self::Loudness(lufs) => write!(f, "{lufs} LUFS"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportAct {
    What(What),
    Format(Format),
    Level(Level),
    Rate(u32),
    Stems(bool),
    Start,
    To(Option<PathBuf>),
    Cancel,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingsAct {
    Palette(String),
    Output(Route),
    Input(Route),
    Keyboards(bool),
    Reconnect,
    Transport(bool),
    LeadZestBay(bool),
    Begins(Begins),
    AtEnd(AtEnd),
    LinesUp(bool),
    Replaces(bool),
    Punches(bool),
    Cores(bool),
    TypeNotes(bool),
    Scale(f32),
    AddPluginFolder,
    RemovePluginFolder(PathBuf),
    ControllerScript(String),
    ControllerPort(Option<String>),
}

#[derive(Debug, Clone)]
pub enum Message {
    Nothing,
    Tick,
    Key(keyboard::Event),
    Resized(window::Id, Size),
    InWindow(window::Id, Box<Message>),
    Detach(Dock),
    Dropped(PathBuf),
    CloseRequested(window::Id),
    Param(ParamTarget, f32),
    ParamOnce(ParamTarget, f32),
    ParamDone,
    ParamMenu(ParamTarget, Point),
    Hint(ParamTarget),
    TypeValue(ParamTarget),
    Formula(AutomationId),
    Automate(ParamTarget),
    OpenPopup(Popup, Point),
    ClosePopup,
    CloseDialog,
    Text(String),
    Submit,
    DockHeight(f32),
    Dock(Dock),
    ToggleBrowser,
    Play,
    Stop,
    Record,
    RecordAudio,
    Metronome,
    SongMode(bool),
    Meter(Meter),
    Undo,
    Redo,
    New,
    Open,
    OpenPath(PathBuf),
    OpenAutosave,
    Save,
    SaveAs,
    SaveTo(Option<PathBuf>),
    Saved(PathBuf, Result<u64, String>),
    OpenedCopy(PathBuf, Result<Box<(Project, zestloops_model::file::SampleData)>, String>),
    Opened(PathBuf, Result<Box<(Project, zestloops_model::file::SampleData)>, String>),
    Discard(After),
    SaveThen(After),
    ShowExport,
    ShowSettings,
    ShowKeys,
    Export(ExportAct),
    Exported(Result<String, String>),
    ImportMidi,
    ImportMidiFile(PathBuf),
    ExportMidi,
    Script(ScriptAct),
    DesktopMode(iced::theme::Mode),
    Patch(PatchAct),
    Pads(crate::pads::PadAct),
    ExportSong,
    ExportSongTo(Option<PathBuf>),
    SongExported(Result<String, String>),
    SongImported(PathBuf, Result<Box<zestloops_model::dawproject::Imported>, String>),
    ExportMidiTo(Option<PathBuf>),
    SampleLoaded(Result<Loaded, (SampleId, String)>),
    PreviewLoaded(Result<std::sync::Arc<zestloops_dsp::Sample>, String>),
    Settings(SettingsAct),
    FolderPicked(Option<PathBuf>, bool),
    Rename(Naming),
    Colour(Naming, u32),
    Pattern(PatternId),
    NextPattern(i32),
    AddPattern,
    NamePattern,
    FirstPattern,
    NumberedPattern(usize),
    InsertPattern(PatternId),
    MovePattern(PatternId, i32),
    SplitPattern(PatternId),
    SelectPattern(PatternId),
    ShowPattern,
    PatternMenu(PatternId, Point),
    ClonePattern(PatternId),
    RemovePattern(PatternId),
    PatternSteps(usize),
    Channel(ChannelId),
    OpenChannel(ChannelId),
    OpenNotes(ChannelId),
    Step(ChannelId, usize, bool),
    StepRange(ChannelId, usize, usize, bool),
    StepsDone,
    MuteChannel(ChannelId),
    SoloChannel(ChannelId),
    RouteChannel(ChannelId, TrackId),
    RouteToNewTrack(ChannelId),
    CloneChannel(ChannelId),
    RemoveChannel(ChannelId),
    MoveChannel(ChannelId, i32),
    FillSteps(ChannelId, usize),
    ClearSteps(ChannelId),
    ShiftSteps(ChannelId, i32),
    RepeatSteps(ChannelId, Option<usize>),
    Drag(crate::drag::DragAct),
    FindTempo(ClipId, bool),
    FoundTempo(ClipId, bool, Option<f64>),
    WritePlayed,
    PlayChannel(ChannelId, bool),
    Instrument(Option<ChannelId>, DeviceChoice),
    Track(TrackId),
    AddTrack,
    RemoveTrack(TrackId),
    MuteTrack(TrackId),
    SoloTrack(TrackId),
    InvertTrack(TrackId),
    ToggleSend(TrackId, TrackId),
    Effect(TrackId, DeviceChoice),
    ChannelEffect(ChannelId, DeviceChoice),
    PatternEffect(PatternId, DeviceChoice),
    LimitSlot(SlotId, PatternId),
    FreeSlot(SlotId),
    RackScroll(f64),
    OpenSlot(SlotId),
    ToggleSlot(SlotId),
    MoveSlot(SlotId, i32),
    RemoveSlot(SlotId),
    Sidechain(SlotId, Option<TrackId>),
    PluginWindow(PluginOwner),
    RestartPlugin(PluginOwner),
    PluginTempo(PluginOwner, bool),
    PluginSearch(String),
    AddLane,
    RemoveLane(LaneId),
    RemoveAutomation(AutomationId),
    ShowAutomation(AutomationId),
    RouteClip(ClipId, TrackId),
    Separate(ClipId),
    Separated(ClipId, Result<Arc<crate::stems::Parts>, String>),
    ShowTrack(TrackId),
    RackGraph(Option<Property>),
    SeekPattern(f64),
    StepValue(ChannelId, usize, f32),
    Preset(PluginOwner, PresetChoice),
    RemovePreset(PluginOwner, String),
    Program(ChannelId, u8),
    NewBand,
    Stretched(StretchKey, Arc<Sample>),
    Learn(ParamTarget),
    Unlink(ParamTarget),
    Tap,
    WriteSlices(ChannelId),
    Bounce(ClipId),
    Bounced(ClipId, Result<(PathBuf, f64), String>),
    RenderTrack(TrackId, bool),
    RenderedTrack(TrackId, bool, Result<(PathBuf, f64), String>),
    Unfreeze(TrackId),
    TrackIn(TrackId),
    ArmTrack(TrackId),
    HearInput(TrackId),
    TrackSource(TrackId, Option<TrackSource>),
    InsertEnd(SlotId, bool, Option<TrackSource>),
    MeasureInsert(SlotId),
    TrackOut(TrackId),
    CutGroup(ChannelId, u8),
    PlayAlso(ChannelId, ChannelId),
    SetOut(ChannelId, u8, Option<TrackId>),
    SeparateOuts(ChannelId, u8),
    MonoOuts(ChannelId),
    Spread(ChannelId, usize),
    RandomSteps(ChannelId, f32),
    RandomLevels(ChannelId),
    Group(ChannelId, String),
    ShowGroup(Option<String>),
    Motion(MotionAct),
    Launch(LaunchAct),
    Editor(EditorAct),
    RestartLoudness,
    HistoryTo(i32),
    NewFrom(PathBuf),
    RemoveTemplate(PathBuf),
    OpenVersion(PathBuf),
    TrackPreset(TrackId, String),
    RemoveTrackPreset(String),
    CloneTrack(TrackId),
    ChooseKeys(Option<&'static str>),
    ResetKeys(&'static str),
    LearnGlobal(Option<&'static str>),
    UnlinkGlobal(&'static str),
    ShowMidi,
    PlayingPage(bool),
    SendBefore(TrackId, TrackId),
    Notes(NotesAct),
    Song(SongAct),
    Browser(BrowserAct),
    ShowZestBay,
    BaySession(Option<String>),
    SwitchBay(String),
    MoveToBay(TrackId),
}
