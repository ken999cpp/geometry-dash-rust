//! Music preview and tempo landmarks aligned to the editor's world coordinates.
mod analysis;

use super::{
    Game, Screen, audio,
    native_menu::{add, n},
    ui::Action,
};
use crate::{
    constants::{CUBE_SIZE, GD_SCALE, SPEED},
    editor::Editor,
    storage::MusicChannel,
};
use analysis::{Analysis, WINDOWS_PER_SECOND};
use bevy::{
    audio::{AudioSinkPlayback, Volume},
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
    ui::{FocusPolicy, RelativeCursorPosition},
};
use std::time::Duration;

const LEFT: f32 = 46.;
const RIGHT: f32 = 122.;
const TOP: f32 = 45.;
const HEIGHT: f32 = 53.;
const BARS: usize = 176;
const AMBER: Color = Color::srgb_u8(255, 195, 91);
const CYAN: Color = Color::srgb_u8(82, 189, 225);

#[derive(Resource, Default)]
pub(super) struct MusicTimeline {
    track: Option<Track>,
    cursor: Option<f64>,
    preview_at: Option<f64>,
}

struct Track {
    reference: String,
    audio: Handle<AudioSource>,
    analysis: TrackAnalysis,
}

enum TrackAnalysis {
    Loading,
    Analyzing(Task<Result<Analysis, &'static str>>),
    Ready(Analysis),
    Error(&'static str),
}

impl MusicTimeline {
    fn analysis(&self) -> Option<&Analysis> {
        match &self.track.as_ref()?.analysis {
            TrackAnalysis::Ready(data) => Some(data),
            _ => None,
        }
    }

    pub(super) fn previewing(&self) -> bool {
        self.preview_at.is_some()
    }

    pub(super) fn snap_x(&self, x: f64) -> Option<f64> {
        let data = self.analysis()?;
        let time = world_time(x);
        let at = data.beats.partition_point(|beat| *beat < time);
        at.checked_sub(1)
            .and_then(|index| data.beats.get(index))
            .into_iter()
            .chain(data.beats.get(at))
            .min_by(|a, b| (*a - time).abs().total_cmp(&(*b - time).abs()))
            .filter(|beat| (*beat - time).abs() <= 0.22)
            .map(|&beat| world_x(beat))
    }
}

pub(super) struct TimelinePlugin;
impl Plugin for TimelinePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MusicTimeline>()
            .add_systems(
                Update,
                (load_track, preview).chain().before(super::FrameSet::World),
            )
            .add_systems(
                Update,
                (sync_panel, draw_strip, draw_cursor)
                    .chain()
                    .after(super::ui::rebuild)
                    .in_set(super::FrameSet::Interface),
            );
    }
}

fn world_time(x: f64) -> f64 {
    (x - CUBE_SIZE / 2.) / SPEED
}

fn world_x(time: f64) -> f64 {
    time.mul_add(SPEED, CUBE_SIZE / 2.)
}

fn track_window(editor: &Editor, window: &Window) -> (f64, f64) {
    let half = f64::from(window.width()) / f64::from(window.height()) * 160.;
    let per_point = GD_SCALE / editor.zoom;
    (
        world_time(editor.camera.x + (f64::from(LEFT) - half) * per_point),
        world_time(editor.camera.x + (half - f64::from(RIGHT)) * per_point),
    )
}

fn active(game: &Game) -> bool {
    game.screen == Screen::Editor
        && !game.settings_open
        && game.exit_dialog.is_none()
        && game.prompt.is_none()
        && game.editor.as_ref().is_some_and(|e| {
            e.timeline_open
                && !e.view_only
                && !e.pause_open
                && !e.settings_open
                && !e.files_open
                && !e.start_settings_open
        })
}

pub(super) fn covers_canvas(position: Vec2, size: Vec2) -> bool {
    let native = position / (size.y / 320.);
    let width = size.x / (size.y / 320.);
    (LEFT..width - RIGHT).contains(&native.x) && (TOP..TOP + HEIGHT).contains(&native.y)
}

fn load_track(
    game: Res<Game>,
    server: Res<AssetServer>,
    sources: Res<Assets<AudioSource>>,
    mut timeline: ResMut<MusicTimeline>,
) {
    if !active(&game) {
        return;
    }
    let reference = &game.editor.as_ref().unwrap().level.music;
    if reference.is_empty() {
        *timeline = MusicTimeline::default();
        return;
    }
    if timeline
        .track
        .as_ref()
        .is_none_or(|track| track.reference != *reference)
    {
        *timeline = MusicTimeline {
            track: Some(Track {
                reference: reference.clone(),
                audio: server.load(audio::audio_path(reference)),
                analysis: TrackAnalysis::Loading,
            }),
            ..default()
        };
    }
    let track = timeline.track.as_mut().unwrap();
    match &mut track.analysis {
        TrackAnalysis::Loading => {
            if let Some(source) = sources.get(&track.audio) {
                let bytes = source.bytes.clone();
                track.analysis = TrackAnalysis::Analyzing(
                    AsyncComputeTaskPool::get().spawn(async move { analysis::analyze(&bytes) }),
                );
            } else if matches!(
                server.get_load_state(track.audio.id()),
                Some(bevy::asset::LoadState::Failed(_))
            ) {
                track.analysis = TrackAnalysis::Error("Song could not be loaded");
            }
        }
        TrackAnalysis::Analyzing(task) => {
            if let Some(result) = check_ready(task) {
                track.analysis = match result {
                    Ok(data) => TrackAnalysis::Ready(data),
                    Err(message) => TrackAnalysis::Error(message),
                };
            }
        }
        _ => {}
    }
}

#[derive(Component)]
struct PreviewAudio;

#[derive(Component, Clone, Copy)]
enum PreviewControl {
    Toggle,
    Previous,
    Next,
}
#[derive(Component)]
struct TimelinePanel;
#[derive(Component)]
struct Plot;
#[derive(Component)]
struct Bar(usize);
#[derive(Component)]
struct Playhead;
#[derive(Component)]
struct TimelineStatus;
#[derive(Component)]
struct PreviewCaption;

#[allow(clippy::too_many_arguments)]
fn preview(
    mut commands: Commands,
    mut game: ResMut<Game>,
    mut timeline: ResMut<MusicTimeline>,
    windows: Query<&Window>,
    streams: Query<(Entity, Option<&AudioSink>), With<PreviewAudio>>,
    controls: Query<(&Interaction, &PreviewControl)>,
    plot: Query<&RelativeCursorPosition, With<Plot>>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
) {
    let stream = streams.single().ok();
    let Ok(window) = windows.single() else { return };
    if !active(&game) || !window.focused || timeline.analysis().is_none() {
        timeline.preview_at = None;
        if let Some((entity, _)) = stream {
            commands.entity(entity).despawn();
        }
        return;
    }

    let duration = timeline.analysis().unwrap().duration;
    if let Some((entity, sink)) = stream {
        if let (Some(start), Some(sink)) = (timeline.preview_at, sink) {
            let time = (start + sink.position().as_secs_f64()).min(duration);
            timeline.cursor = Some(time);
            game.editor.as_mut().unwrap().camera.x = world_x(time);
            if sink.empty() || time >= duration {
                timeline.preview_at = None;
                commands.entity(entity).despawn();
            }
        } else if timeline.preview_at.is_none() {
            commands.entity(entity).despawn();
        }
    }

    let editor = game.editor.as_ref().unwrap();
    let (left, right) = track_window(editor, window);
    let at = timeline
        .cursor
        .unwrap_or_else(|| world_time(editor.camera.x))
        .clamp(0., duration);
    let key_toggle = keys.just_pressed(KeyCode::Space);
    let clicked = mouse.just_pressed(MouseButton::Left);
    let control = clicked
        .then(|| {
            controls.iter().find_map(|(interaction, control)| {
                (*interaction == Interaction::Pressed).then_some(*control)
            })
        })
        .flatten();

    let mut restart = false;
    if key_toggle || matches!(control, Some(PreviewControl::Toggle)) {
        timeline.preview_at = if timeline.previewing() {
            None
        } else {
            Some(if at < duration { at } else { 0. })
        };
        restart = true;
    } else if matches!(
        control,
        Some(PreviewControl::Previous | PreviewControl::Next)
    ) {
        let beats = &timeline.analysis().unwrap().beats;
        let target = match control {
            Some(PreviewControl::Previous) => beats.iter().rev().find(|beat| **beat < at - 0.016),
            _ => beats.iter().find(|beat| **beat > at + 0.016),
        };
        if let Some(&target) = target {
            timeline.cursor = Some(target);
            game.editor.as_mut().unwrap().camera.x = world_x(target);
            if timeline.previewing() {
                timeline.preview_at = Some(target);
                restart = true;
            }
        }
    } else if clicked
        && let Ok(cursor) = plot.single()
        && cursor.cursor_over()
        && let Some(p) = cursor.normalized
    {
        let target = (left + (right - left) * f64::from(p.x + 0.5)).clamp(0., duration);
        timeline.cursor = Some(target);
        if timeline.previewing() {
            timeline.preview_at = Some(target);
            restart = true;
        }
    }
    if restart {
        if let Some((entity, _)) = stream {
            commands.entity(entity).try_despawn();
        }
        if let Some(start) = timeline.preview_at {
            timeline.cursor = Some(start);
            commands.spawn((
                PreviewAudio,
                AudioPlayer::new(timeline.track.as_ref().unwrap().audio.clone()),
                PlaybackSettings {
                    start_position: Some(Duration::from_secs_f64(start)),
                    volume: Volume::Linear(
                        game.profile.settings.volume(MusicChannel::Level) as f32 / 100.,
                    ),
                    ..PlaybackSettings::ONCE
                },
            ));
        }
    }
}

fn text(commands: &mut Commands, parent: Entity, label: &str, size: f32) -> Entity {
    add(
        commands,
        parent,
        (
            Text::new(label),
            TextFont {
                font_size: FontSize::Vh(size * 100. / 320.),
                ..default()
            },
            TextColor(Color::srgb_u8(214, 226, 239)),
            FocusPolicy::Pass,
        ),
    )
}

pub(super) fn build_toggle(commands: &mut Commands, root: Entity, editor: &Editor) {
    let toggle = add(
        commands,
        root,
        (
            Button,
            Action::EditorTimeline,
            BackgroundColor(Color::srgb_u8(25, 39, 61)),
            Node {
                position_type: PositionType::Absolute,
                left: n(5.),
                top: n(205.),
                width: n(37.),
                height: n(17.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ),
    );
    text(
        commands,
        toggle,
        if editor.timeline_open {
            "Audio -"
        } else {
            "Audio +"
        },
        7.5,
    );
}

fn sync_panel(mut commands: Commands, game: Res<Game>, panels: Query<Entity, With<TimelinePanel>>) {
    if !active(&game) {
        for entity in &panels {
            commands.entity(entity).despawn();
        }
        return;
    }
    if !panels.is_empty() {
        return;
    }
    let panel = commands
        .spawn((
            TimelinePanel,
            GlobalZIndex(2),
            Name::new("Music timeline"),
            BackgroundColor(Color::srgba_u8(13, 23, 41, 247)),
            Node {
                position_type: PositionType::Absolute,
                left: n(LEFT),
                right: n(RIGHT),
                top: n(TOP),
                height: n(HEIGHT),
                overflow: Overflow::clip(),
                border_radius: BorderRadius::all(n(3.)),
                ..default()
            },
        ))
        .id();
    let commands = &mut commands;
    let header = add(
        commands,
        panel,
        Node {
            width: percent(100),
            height: n(20.),
            align_items: AlignItems::Center,
            column_gap: n(3.),
            padding: UiRect::horizontal(n(4.)),
            ..default()
        },
    );
    for (control, title, caption, width) in [
        (PreviewControl::Toggle, "Play", "Preview song (Space)", 25.),
        (PreviewControl::Previous, "<", "Previous strong beat", 13.),
        (PreviewControl::Next, ">", "Next strong beat", 13.),
    ] {
        let button = add(
            commands,
            header,
            (
                Button,
                control,
                Name::new(caption),
                BackgroundColor(Color::srgb_u8(41, 63, 93)),
                Node {
                    width: n(width),
                    height: n(13.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        );
        let label = text(commands, button, title, 8.);
        if matches!(control, PreviewControl::Toggle) {
            commands.entity(label).insert(PreviewCaption);
        }
    }
    let label = text(commands, header, "", 7.5);
    commands.entity(label).insert(TimelineStatus);
    let plot = add(
        commands,
        panel,
        (
            Plot,
            Button,
            RelativeCursorPosition::default(),
            BackgroundColor(Color::srgb_u8(18, 30, 50)),
            Node {
                position_type: PositionType::Absolute,
                top: n(20.),
                bottom: n(2.),
                width: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceAround,
                overflow: Overflow::clip(),
                ..default()
            },
        ),
    );
    for i in 0..BARS {
        add(
            commands,
            plot,
            (
                Bar(i),
                FocusPolicy::Pass,
                BackgroundColor(CYAN),
                Node {
                    width: percent(80. / BARS as f32),
                    height: percent(0.),
                    ..default()
                },
            ),
        );
    }
    add(
        commands,
        plot,
        (
            Playhead,
            FocusPolicy::Pass,
            BackgroundColor(Color::WHITE),
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: px(0.),
                left: percent(50.),
                width: n(0.7),
                height: percent(100.),
                ..default()
            },
        ),
    );
}

#[allow(clippy::type_complexity)]
fn draw_strip(
    game: Res<Game>,
    timeline: Res<MusicTimeline>,
    windows: Query<&Window>,
    mut bars: Query<(&Bar, &mut Node, &mut BackgroundColor), Without<Playhead>>,
    mut playhead: Query<(&mut Node, &mut Visibility), With<Playhead>>,
    mut caption: Query<&mut Text, (With<PreviewCaption>, Without<TimelineStatus>)>,
    mut status: Query<&mut Text, With<TimelineStatus>>,
) {
    let (Some(editor), Ok(window), Ok(mut status)) =
        (game.editor.as_ref(), windows.single(), status.single_mut())
    else {
        return;
    };
    let (left, right) = track_window(editor, window);
    let data = timeline.analysis();
    let message = match timeline.track.as_ref().map(|t| &t.analysis) {
        None => "Choose a song in Level Settings".into(),
        Some(TrackAnalysis::Loading | TrackAnalysis::Analyzing(_)) => "Analyzing song...".into(),
        Some(TrackAnalysis::Error(error)) => (*error).into(),
        Some(TrackAnalysis::Ready(_)) => format!(
            "{:.2} s / {:.2} s   Amber = strong hit",
            timeline
                .cursor
                .unwrap_or_else(|| world_time(editor.camera.x))
                .max(0.),
            data.unwrap().duration,
        ),
    };
    if status.0 != message {
        status.0 = message;
    }
    if let Ok(mut caption) = caption.single_mut() {
        let value = if timeline.previewing() {
            "Pause"
        } else {
            "Play"
        };
        if caption.0 != value {
            caption.0 = value.into();
        }
    }
    let step = (right - left) / BARS as f64;
    for (bar, mut node, mut color) in &mut bars {
        let start = left + bar.0 as f64 * step;
        let end = start + step;
        let (peak, hit) = data.map_or((0., false), |data| {
            let first = ((start * WINDOWS_PER_SECOND).floor() as usize).min(data.peaks.len());
            let last = ((end * WINDOWS_PER_SECOND).ceil() as usize).min(data.peaks.len());
            let peak = data.peaks[first..last].iter().copied().fold(0., f32::max);
            let beat = data.beats.partition_point(|beat| *beat < start);
            (peak, data.beats.get(beat).is_some_and(|at| *at < end))
        });
        let height = percent(if hit { 100. } else { peak * 90. });
        let tint = if hit { AMBER } else { CYAN };
        if node.height != height {
            node.height = height;
        }
        if color.0 != tint {
            color.0 = tint;
        }
    }
    if let Ok((mut node, mut visibility)) = playhead.single_mut() {
        let fraction = timeline.cursor.map(|t| (t - left) / (right - left));
        if let Some(p) = fraction.filter(|f| (0. ..=1.).contains(f)) {
            node.left = percent((100. * p) as f32);
            *visibility = Visibility::Inherited;
        } else {
            *visibility = Visibility::Hidden;
        }
    }
}

fn draw_cursor(game: Res<Game>, timeline: Res<MusicTimeline>, mut gizmos: Gizmos) {
    if !active(&game) {
        return;
    }
    let (Some(cursor), Some(editor)) = (timeline.cursor, game.editor.as_ref()) else {
        return;
    };
    let half_height = crate::constants::VIEWPORT_HEIGHT / (2. * editor.zoom);
    let x = world_x(cursor) as f32;
    let world_top = editor.camera.y + half_height;
    let units = GD_SCALE / editor.zoom;
    gizmos.line_2d(
        Vec2::new(x, (world_top - units * f64::from(TOP + HEIGHT)) as f32),
        Vec2::new(x, (world_top - units * 210.) as f32),
        CYAN.with_alpha(0.7),
    );
}
