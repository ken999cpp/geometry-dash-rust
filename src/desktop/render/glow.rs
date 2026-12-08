//! Soft halos around geometric obstacles, independent of their artwork.
use super::LevelVisual;
use bevy::{
    asset::RenderAssetUsages,
    image::ImageSampler,
    prelude::*,
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};

const MASK_SIZE: u32 = 96;
const OUTLINE: f32 = 0.32;
const FALLOFF: f32 = 0.18;

#[derive(Clone, Copy)]
enum Shape {
    Box,
    Triangle,
    Oval,
}

impl Shape {
    fn distance(self, p: Vec2) -> f32 {
        match self {
            Self::Box => {
                let edge = p.abs() - Vec2::splat(OUTLINE - 0.035);
                edge.max(Vec2::ZERO).length() + edge.max_element().min(0.) - 0.035
            }
            Self::Triangle => {
                let p = Vec2::new(p.x.abs(), p.y);
                let from_tip = p - Vec2::new(0., OUTLINE);
                let slope = Vec2::new(OUTLINE, -2. * OUTLINE);
                let along = (from_tip.dot(slope) / slope.length_squared()).clamp(0., 1.);
                let side_distance = (from_tip - slope * along).length();
                let base_distance = (p - Vec2::new(p.x.min(OUTLINE), -OUTLINE)).length();
                let inside = p.y >= -OUTLINE && p.y + 2. * p.x <= OUTLINE;
                let distance = side_distance.min(base_distance);
                if inside { -distance } else { distance }
            }
            Self::Oval => p.length() - OUTLINE,
        }
    }

    fn image(self) -> Image {
        let mut pixels = Vec::with_capacity((MASK_SIZE * MASK_SIZE * 4) as usize);
        for y in 0..MASK_SIZE {
            for x in 0..MASK_SIZE {
                let p = (Vec2::new(x as f32, (MASK_SIZE - 1 - y) as f32) + 0.5) / MASK_SIZE as f32
                    - 0.5;
                let distance = self.distance(p);
                let strength = (1. - distance.abs() / FALLOFF).max(0.).powi(3);
                let weight = 1. + 0.45 * (distance / FALLOFF).clamp(-1., 0.);
                pixels.extend_from_slice(&[
                    255,
                    255,
                    255,
                    (255. * strength * weight).round() as u8,
                ]);
            }
        }
        let mut image = Image::new(
            Extent3d {
                width: MASK_SIZE,
                height: MASK_SIZE,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.sampler = ImageSampler::linear();
        image
    }
}

#[derive(Resource)]
pub(super) struct GlowArt {
    square: Handle<Image>,
    triangle: Handle<Image>,
    oval: Handle<Image>,
}

#[derive(Component)]
pub(super) struct ObstacleGlow;

pub(super) fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(GlowArt {
        square: images.add(Shape::Box.image()),
        triangle: images.add(Shape::Triangle.image()),
        oval: images.add(Shape::Oval.image()),
    });
}

impl GlowArt {
    pub(super) fn spawn(
        &self,
        commands: &mut Commands,
        kind: &str,
        sprite: &Sprite,
        mut transform: Transform,
    ) {
        let Some(mut outline) = sprite.custom_size else {
            return;
        };
        let (image, color) = match kind {
            "block" | "platform" => (&self.square, Color::srgba_u8(155, 169, 255, 102)),
            "spike" | "minispike" => (&self.triangle, Color::srgba_u8(255, 119, 160, 140)),
            "special_object" => (&self.triangle, Color::srgba_u8(255, 119, 160, 95)),
            "yellow_orb" => (&self.oval, Color::srgba_u8(255, 201, 88, 123)),
            "jump_pad" => {
                let offset = outline.y * if sprite.flip_y { 0.40 } else { -0.40 };
                transform.translation += transform.rotation * Vec3::new(0., offset, 0.);
                outline.y *= 0.28;
                (&self.oval, Color::srgba_u8(255, 201, 88, 123))
            }
            kind if kind.ends_with("portal") || kind.ends_with("Portal") => {
                outline *= Vec2::new(0.52, 0.83);
                (&self.oval, Color::srgba_u8(103, 241, 238, 114))
            }
            _ => return,
        };
        transform.translation.z = -1.;
        commands.spawn((
            LevelVisual,
            ObstacleGlow,
            Sprite {
                image: image.clone(),
                color,
                custom_size: Some(outline / (2. * OUTLINE)),
                flip_x: sprite.flip_x,
                flip_y: sprite.flip_y,
                ..default()
            },
            transform,
        ));
    }
}
