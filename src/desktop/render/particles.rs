//! Small world-space sparks emitted by the simulation and drawn from a fixed sprite pool.
use super::{Game, Screen, depth, point, ship_pose};
use crate::{
    constants::DT,
    simulation::{Player, PlayerMode},
};
use bevy::prelude::*;

const MAX_SPARKS: usize = 32;
const EXHAUST_INTERVAL: u8 = 5;

#[derive(Clone, Copy)]
struct Spark {
    origin: Vec2,
    velocity: Vec2,
    acceleration: Vec2,
    age: f32,
    lifetime: f32,
    size: Vec2,
    color: Color,
}

#[derive(Default)]
pub(in crate::desktop) struct PlayerParticles {
    sparks: [Option<Spark>; MAX_SPARKS],
    cursor: usize,
    ticks_to_exhaust: u8,
}

impl PlayerParticles {
    pub(in crate::desktop) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(in crate::desktop) fn tick(&mut self, player: &Player, thrust: bool, cube_landed: bool) {
        for slot in &mut self.sparks {
            if let Some(spark) = slot {
                spark.age += DT as f32;
                if spark.age >= spark.lifetime {
                    *slot = None;
                }
            }
        }

        if player.mode == PlayerMode::Ship && thrust {
            if self.ticks_to_exhaust == 0 {
                let (body_offset, rotation) = ship_pose(player.rotation);
                let nozzle_y = if player.gravity > 0. { 6. } else { -6. };
                let nozzle = (rotation * Vec3::new(-43., nozzle_y, 0.)).truncate();
                let spread = [-38., 26., -13., 49.][self.cursor % 4];
                let speed = 155. + (self.cursor % 3) as f32 * 60.;
                let velocity = (rotation * Vec3::new(-speed, spread, 0.)).truncate();
                self.emit(Spark {
                    origin: point(player.position) + body_offset.truncate() + nozzle,
                    velocity,
                    acceleration: velocity * -1.6,
                    age: 0.,
                    lifetime: 0.20 + (self.cursor % 3) as f32 * 0.035,
                    size: Vec2::new(14., 7.) + Vec2::splat((self.cursor % 3) as f32 * 2.),
                    color: Color::srgb_u8(255, 195, 86),
                });
                self.ticks_to_exhaust = EXHAUST_INTERVAL;
            }
            self.ticks_to_exhaust -= 1;
        } else {
            self.ticks_to_exhaust = 0;
        }

        if cube_landed {
            self.land(player);
        }
    }

    fn emit(&mut self, spark: Spark) {
        self.sparks[self.cursor] = Some(spark);
        self.cursor = (self.cursor + 1) % MAX_SPARKS;
    }

    fn land(&mut self, player: &Player) {
        let surface = player.gravity as f32;
        let edge = point(player.position) + Vec2::Y * (surface * player.mode.size().y as f32 / 2.);
        for (i, (horizontal, lift)) in [
            (-230., 100.),
            (-195., 151.),
            (-150., 83.),
            (-114., 123.),
            (-58., 172.),
            (-20., 91.),
            (38., 112.),
            (105., 72.),
        ]
        .into_iter()
        .enumerate()
        {
            self.emit(Spark {
                origin: edge + Vec2::new(i as f32 * 8. - 28., -surface * 3.),
                velocity: Vec2::new(horizontal, -surface * lift),
                acceleration: Vec2::Y * (surface * 520.),
                age: 0.,
                lifetime: 0.18 + (i % 3) as f32 * 0.032,
                size: Vec2::new(8., 4.) + Vec2::splat((i % 3) as f32),
                color: Color::srgb_u8(137, 245, 230),
            });
        }
    }
}

#[derive(Component)]
pub(super) struct SparkSprite(usize);

pub(super) fn setup(mut commands: Commands) {
    for index in 0..MAX_SPARKS {
        commands.spawn((
            SparkSprite(index),
            Sprite::from_color(Color::WHITE, Vec2::ONE),
            Transform::from_xyz(0., 0., depth::PLAYER - 2.),
            Visibility::Hidden,
        ));
    }
}

pub(super) fn animate(
    game: Res<Game>,
    time: Res<Time<Fixed>>,
    mut sprites: Query<(&SparkSprite, &mut Sprite, &mut Transform, &mut Visibility)>,
) {
    let visible = matches!(game.screen, Screen::Playing | Screen::Paused) && game.attempt.playing();
    let lag = if game.screen == Screen::Playing {
        (1. - time.overstep_fraction()) * DT as f32
    } else {
        0.
    };
    for (slot, mut sprite, mut transform, mut visibility) in &mut sprites {
        let Some(spark) = game.player_particles.sparks[slot.0].filter(|_| visible) else {
            if *visibility != Visibility::Hidden {
                *visibility = Visibility::Hidden;
            }
            continue;
        };
        let age = (spark.age - lag).max(0.);
        let remaining = 1. - age / spark.lifetime;
        let position = spark.origin + spark.velocity * age + spark.acceleration * (0.5 * age * age);
        let direction = spark.velocity + spark.acceleration * age;
        transform.translation = position.extend(depth::PLAYER - 2.);
        transform.rotation = Quat::from_rotation_z(direction.to_angle());
        sprite.color = spark.color.with_alpha(remaining.powi(2));
        sprite.custom_size = Some(spark.size * (0.4 + 0.6 * remaining));
        *visibility = Visibility::Visible;
    }
}

pub(in crate::desktop) fn landed(was_airborne_cube: bool, player: &Player) -> bool {
    was_airborne_cube && player.mode == PlayerMode::Cube && player.grounded
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Point;

    #[test]
    fn exhaust_emits_on_press_and_expires_after_release() {
        let mut particles = PlayerParticles::default();
        let ship = Player {
            mode: PlayerMode::Ship,
            position: Point::new(100., 500.),
            ..default()
        };
        particles.tick(&ship, true, false);
        assert!(particles.sparks[0].unwrap().origin.x < ship.position.x as f32);
        for _ in 0..240 {
            particles.tick(&ship, false, false);
        }
        assert!(particles.sparks.iter().all(Option::is_none));
        assert_eq!(particles.cursor, 1);
    }

    #[test]
    fn cube_burst_starts_at_the_contact_edge_for_each_gravity() {
        for gravity in [-1., 1.] {
            let mut particles = PlayerParticles::default();
            let cube = Player {
                gravity,
                position: Point::new(100., 500.),
                ..default()
            };
            particles.tick(&cube, false, landed(true, &cube));
            assert_eq!(particles.sparks.iter().flatten().count(), 8);
            for spark in particles.sparks.iter().flatten() {
                let offset = spark.origin.y - cube.position.y as f32;
                assert_eq!(offset, gravity as f32 * 37.);
                assert!(spark.velocity.y * (gravity as f32) < 0.);
            }
            assert!(!landed(false, &cube));
        }
    }
}
