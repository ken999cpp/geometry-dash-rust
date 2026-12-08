//! World-space effects at the player spawn and collision points.
use super::{Game, Screen, depth, point};
use crate::{constants, simulation::Status};
use bevy::prelude::*;

const PRIMARY: Color = Color::srgb_u8(125, 255, 0);
const SECONDARY: Color = Color::srgb_u8(0, 255, 255);
const FRAGMENTS: usize = 24;
const PULSE_DURATION: f32 = 0.28;

#[derive(Component)]
pub(super) struct DeathFragment {
    velocity: Vec2,
    spin: f32,
    lifetime: f32,
    size: f32,
    color: Color,
}

pub(super) fn setup(mut commands: Commands) {
    for i in 0..FRAGMENTS {
        // Distribute fragments around the impact without tying the burst to frame rate.
        let direction = Vec2::from_angle(i as f32 * 2.3999631);
        let speed = 180. + (i * 79 % 340) as f32;
        commands.spawn((
            DeathFragment {
                velocity: direction * speed,
                spin: (i as i32 % 7 - 3) as f32 * 2.5,
                lifetime: 0.32 + (i * 13 % 25) as f32 * 0.01,
                size: 8. + (i * 7 % 15) as f32,
                color: if i % 3 == 0 { SECONDARY } else { PRIMARY },
            },
            Sprite::from_color(Color::WHITE, Vec2::ONE),
            Transform::from_xyz(0., 0., depth::PLAYER + 1.),
            Visibility::Hidden,
        ));
    }
}

pub(super) fn spawn_blink(age: Option<f64>) -> bool {
    age.is_some_and(|age| {
        age < constants::SPAWN_RIPPLE_COUNT as f64 * constants::SPAWN_BLINK_INTERVAL
            && age % constants::SPAWN_BLINK_INTERVAL < constants::SPAWN_BLINK_INTERVAL / 2.
    })
}

pub(super) fn animate(
    game: Res<Game>,
    mut gizmos: Gizmos,
    mut fragments: Query<(&DeathFragment, &mut Sprite, &mut Transform, &mut Visibility)>,
) {
    let in_level = matches!(game.screen, Screen::Playing | Screen::Paused);
    if in_level && let Some(age) = game.attempt.spawn_age {
        for i in 0..constants::SPAWN_RIPPLE_COUNT {
            let t =
                (age - i as f64 * constants::SPAWN_BLINK_INTERVAL) / constants::SPAWN_RIPPLE_TIME;
            if (0. ..1.).contains(&t) {
                let radius = (70. - 68. * t) * constants::GD_SCALE;
                let alpha = (1. - (2. * t - 1.).abs()) as f32;
                gizmos.circle_2d(
                    point(game.spawn_origin),
                    radius as f32,
                    PRIMARY.with_alpha(alpha),
                );
            }
        }
    }

    let impact = game
        .simulation
        .as_ref()
        .filter(|s| {
            in_level
                && matches!(s.status, Status::Dead(_))
                && !game.profile.settings.no_death_effect
        })
        .map(|s| point(s.state.player.position));
    let age = game.attempt.elapsed as f32;
    if let Some(origin) = impact
        && age < PULSE_DURATION
    {
        let t = age / PULSE_DURATION;
        gizmos.circle_2d(
            origin,
            22. + 140. * (1. - (1. - t).powi(2)),
            PRIMARY.with_alpha(1. - t),
        );
    }
    for (fragment, mut sprite, mut transform, mut visibility) in &mut fragments {
        let Some(origin) = impact.filter(|_| age < fragment.lifetime) else {
            if *visibility != Visibility::Hidden {
                *visibility = Visibility::Hidden;
            }
            continue;
        };
        let remaining = 1. - age / fragment.lifetime;
        let offset = fragment.velocity * age + Vec2::NEG_Y * (210. * age * age);
        transform.translation = (origin + offset).extend(depth::PLAYER + 1.);
        transform.rotation = Quat::from_rotation_z(fragment.spin * age);
        sprite.custom_size = Some(Vec2::splat(fragment.size * remaining.sqrt()));
        sprite.color = fragment.color.with_alpha((remaining * 2.).min(1.));
        *visibility = Visibility::Visible;
    }
}
