// Copyright (c) 2026 Parsa Bagheri
// SPDX-License-Identifier: GPL-3.0-or-later

//! Asset loading: import glTF models/textures once through `stickshift-assets` and
//! fit them to the road.
//!
//! Every model the demo draws (the player car, the traffic cars, the roadside
//! buildings, the road tile) is a committed `.glb`/`.gltf`
//! file loaded exactly once via [`AssetCache`] and then shared by handle
//! (the engine's "upload once, reference by handle" rule, applied to whole asset
//! files). This module holds the two load paths — [`load_model`] for a
//! multi-part model whose primitives may or may not carry a texture, and
//! [`load_textured_mesh`] for a single always-textured mesh — plus the *fit*
//! functions ([`fit_transform`], [`city_fit`]) that turn a model's authored
//! bounds into a placement transform, and the small helpers the render pass
//! ([`crate::render`]) uses to compose and pick among loaded parts.

use crate::files::AssetCache;
use stickshift_core::Renderer;
use stickshift_math::glam::{Mat4, Quat, Vec2, Vec3};
use stickshift_math::Transform;
use stickshift_render_api::{
    ColorSpace, MeshData, MeshHandle, TextureData, TextureHandle, VertexFormat, VertexLayout,
};

use crate::config::{
    Paint, AMBULANCE_LEN, CAR_BOTTOM, CAR_LEN, CAR_YAW, CITY_KIT_SCALE, CLEARCOAT_MATERIALS,
    CORNER_LAMP_SHARE, GLASS_BLUE_MIN, GLASS_BLUE_OVER_RED, GLOW_MATERIALS, PAINTS, SIGN_SCALE,
    TAIL_LENS_COLOR, WALL_LENGTH,
};
use crate::cops::Beacon;
use crate::vehicle::Side;

/// What a model part glows as after dark, picked from the name of its material
/// ([`GLOW_MATERIALS`]), or for a City Kit building's glass, its colour
/// ([`is_glass`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Glow {
    /// Never glows: bodywork, glass, walls, roofs.
    None,
    /// A car's headlamps, glowing warm white.
    Headlamp,
    /// A car's tail lights, glowing red.
    TailLight,
    /// A building's windows, glowing with the building's own brightness.
    Window,
    /// One of a police car's roof lamps: dark, until it chases the player and
    /// they flash ([`crate::cops::flash`]).
    Beacon(Beacon),
}

impl Glow {
    /// The glow of a part whose material is called `name`.
    pub(crate) fn of_material(name: Option<&str>) -> Glow {
        name.and_then(|name| {
            GLOW_MATERIALS
                .iter()
                .find(|(material, _)| *material == name)
        })
        .map_or(Glow::None, |(_, glow)| *glow)
    }
}

/// How strongly a part whose material is called `name` is clear-coated
/// ([`CLEARCOAT_MATERIALS`]), or `0`.
fn clearcoat_of_material(name: Option<&str>) -> f32 {
    name.and_then(|name| {
        CLEARCOAT_MATERIALS
            .iter()
            .find(|(material, _)| *material == name)
    })
    .map_or(0.0, |(_, coat)| *coat)
}

/// One drawable piece of an imported model.
///
/// A textured part (`texture` is `Some`) draws on the textured pipeline with its
/// texture bound; an untextured part draws on the Phong pipeline with the
/// material base-color the importer packed as its vertex color.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ModelPart {
    /// The part's fitted model matrix: `fit × node.world`.
    pub(crate) local: Mat4,
    /// The part's uploaded mesh.
    pub(crate) mesh: MeshHandle,
    /// The part's base-color texture, if its material has one.
    pub(crate) texture: Option<TextureHandle>,
    /// What the part glows as after dark.
    pub(crate) glow: Glow,
    /// For a lamp at one of the car's corners, which side it is on: the lamps
    /// a blinker on that side flashes. `None` for every other part.
    pub(crate) corner: Option<Side>,
    /// For a painted car's bodywork, the part's mesh in each of its
    /// [`Paint::colors`]. `None` for every other part.
    pub(crate) paints: Option<[MeshHandle; PAINTS]>,
    /// How strongly the part is clear-coated, from its material's name
    /// ([`CLEARCOAT_MATERIALS`]): a car's paint and glass. `0` for every other
    /// part.
    pub(crate) clearcoat: f32,
}

impl ModelPart {
    /// The mesh to draw the part with on a car in paint `paint` (an index
    /// into its [`Paint::colors`]): the bodywork in that colour, and any other
    /// part as it is.
    pub(crate) fn mesh_in(&self, paint: usize) -> MeshHandle {
        self.paints
            .map_or(self.mesh, |paints| paints[paint % PAINTS])
    }
}

/// An imported model, fitted and uploaded: its parts, and where its headlamps
/// are.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Model {
    /// One part per mesh-node.
    pub(crate) parts: Vec<ModelPart>,
    /// The centres of the model's headlamps in its fitted model space (the
    /// entity's transform places them in the world), left then right: the middle
    /// of each half of the front (`-Z`) lamps in its headlamp-material parts.
    /// Empty for a model without headlamps.
    pub(crate) headlamps: Vec<Vec3>,
    /// Half the model's width (`X`) and half its length (`Z`) in its fitted
    /// model space, measured from its centre: the box its footprint on the
    /// road fills. A fitted car is centred on its origin, so for a car this
    /// is its body's half extents.
    pub(crate) footprint: Vec2,
    /// Half the model's height from its underside, which a fitted car rests
    /// at [`CAR_BOTTOM`]: half its body's height, which tips about its middle
    /// in a crash ([`crate::crash`]).
    pub(crate) half_height: f32,
}

#[cfg(test)]
impl Model {
    /// The model's parts that glow as `glow`.
    pub(crate) fn parts_glowing_as(&self, glow: Glow) -> impl Iterator<Item = &ModelPart> {
        self.parts.iter().filter(move |part| part.glow == glow)
    }
}

/// Import a model through the asset cache and return it, fitted and uploaded:
/// one [`ModelPart`] per mesh-node. The file is parsed + its meshes uploaded
/// exactly once; each mesh's decoded base-color image is uploaded here via
/// `create_texture` (the cache uploads meshes, not textures). `fit` computes the
/// model→world fit transform from the scene bounds ([`fit_transform`] for cars,
/// [`city_fit`] for the city); each part's stored matrix is
/// `fit × node.world` (kept whole, so a sheared glTF hierarchy stays exact) and
/// the render pass only composes it with the entity's placement. Each part's
/// material name decides its [`Glow`], and the headlamp parts' geometry places
/// the model's [`headlamps`](Model::headlamps). A lamp at the car's front or
/// rear is split into one part per corner ([`ModelPart::corner`]), so a blinker
/// can flash one side's corners.
pub(crate) fn load_model(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    fit: fn(&stickshift_assets::SceneAsset) -> Transform,
) -> Model {
    load_painted_model(cache, renderer, path, fit, None)
}

/// [`load_model`], with the parts drawn in `paint`'s material (the car's
/// bodywork) uploaded once in each of its colours as well
/// ([`ModelPart::paints`]), so each car can be drawn in its own.
pub(crate) fn load_painted_model(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    fit: fn(&stickshift_assets::SceneAsset) -> Transform,
    paint: Option<Paint>,
) -> Model {
    load_model_with(cache, renderer, path, fit, paint, None, None, None)
}

/// Two cells of a colour atlas to swap, as (column, row), and the side of a
/// cell in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellSwap {
    /// The two cells.
    pub(crate) cells: [[u32; 2]; 2],
    /// The side of a cell, in pixels.
    pub(crate) size: u32,
}

/// [`load_model`], with two cells of its textures' colour atlas swapped
/// before they are uploaded: the model in other colours, sharing its meshes
/// with the model as it is (the cache uploads them once). The rival is the
/// player's car so, its bodywork's and stripes' colours swapped
/// ([`RIVAL_SWAP_CELLS`](crate::config::RIVAL_SWAP_CELLS)).
pub(crate) fn load_recoloured_model(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    fit: fn(&stickshift_assets::SceneAsset) -> Transform,
    swap: CellSwap,
) -> Model {
    load_model_with(
        cache,
        renderer,
        path,
        fit,
        None,
        Some(Recolour::Swap(swap)),
        None,
        None,
    )
}

/// Cells of a colour atlas to fill, each with a colour of its own (sRGB), as
/// (column, row), and the side of a cell in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellFill {
    /// The cells, and their colours.
    pub(crate) cells: [([u32; 2], [u8; 3]); 2],
    /// The side of a cell, in pixels.
    pub(crate) size: u32,
}

/// How a model's colour atlas is changed before it is uploaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recolour {
    /// Two of its cells swapped.
    Swap(CellSwap),
    /// Cells filled with colours of their own.
    Fill(CellFill),
}

/// [`load_model`], cells of its textures' colour atlas filled with colours of
/// their own before they are uploaded: the model in another paint, sharing
/// its meshes with the model as it is. The player's car in each of its
/// paints ([`CAR_PAINTS`](crate::config::CAR_PAINTS)), its bodywork's cell
/// and its stripes' filled.
pub(crate) fn load_repainted_model(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    fit: fn(&stickshift_assets::SceneAsset) -> Transform,
    fill: CellFill,
) -> Model {
    load_model_with(
        cache,
        renderer,
        path,
        fit,
        None,
        Some(Recolour::Fill(fill)),
        None,
        None,
    )
}

/// [`load_model`], every part of it coloured `black` (a car not to be driven
/// yet, in the showroom, whose shape alone shows): its parts coloured per
/// vertex uploaded again in that colour. A part with a texture keeps it, and
/// is blacked out as it is drawn, by its material's base colour.
pub(crate) fn load_blacked_out_model(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    fit: fn(&stickshift_assets::SceneAsset) -> Transform,
    black: [f32; 3],
) -> Model {
    load_model_with(cache, renderer, path, fit, None, None, None, Some(black))
}

/// One of the city's models (see [`crate::city`]), at [`CITY_KIT_SCALE`] times
/// `scale` ([`city_fit`]). A City Kit's model draws with its kit's colour map
/// `colours` in place of the 1-pixel placeholder the file carries (so the map
/// is decoded once for the kit, not once a model), its glass split off to
/// glow at night if it has `windows`: its triangles that sample the colour
/// map's light blue ([`is_glass`]), drawn as a part of their own that glows
/// as [`Glow::Window`]. The City Kit models give their glass no material of
/// its own, so it is found by colour. A model of a kit with no shared colour
/// map (`colours` none) draws with the textures it carries.
///
/// Its parts of `paint`'s material, if it has one, come in each of its
/// colours ([`ModelPart::paints`]): a street tree's leaves in the fall's.
pub(crate) fn load_city_model(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    scale: f32,
    windows: bool,
    colours: Option<&ColourMap>,
    paint: Option<Paint>,
) -> Model {
    let city = colours.map(|colours| (colours, windows));
    let mut model = load_model_with(cache, renderer, path, city_fit, paint, None, city, None);
    if scale != 1.0 {
        // A prop drawn bigger or smaller than its kit.
        let resize = Mat4::from_scale(Vec3::splat(scale));
        for part in &mut model.parts {
            part.local = resize * part.local;
        }
        model.footprint *= scale;
        // Its top scales; the underside it is measured from does not.
        let top = 2.0 * model.half_height + CAR_BOTTOM;
        model.half_height = (top * scale - CAR_BOTTOM) / 2.0;
    }
    model
}

/// A City Kit's colour map: its pixels, to find its models' glass by
/// ([`is_glass`]), and its uploaded texture, which its models draw with.
#[derive(Debug, Clone)]
pub(crate) struct ColourMap {
    /// Its width and height in pixels.
    pub(crate) size: (u32, u32),
    /// Its pixels, RGBA, row by row from the top.
    pub(crate) rgba8: Vec<u8>,
    /// Its texture.
    pub(crate) texture: TextureHandle,
}

/// Load a colour map carried on a quad ([`load_textured_mesh`]'s assets),
/// keeping its pixels as well as its texture.
pub(crate) fn load_colour_map(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
) -> ColourMap {
    let (_, texture) = load_textured_mesh(cache, renderer, path);
    let asset = cache
        .load(renderer, path)
        .unwrap_or_else(|e| panic!("import colour map {path}: {e}"));
    let image = asset.scene.meshes[0]
        .base_color
        .as_ref()
        .expect("a colour map's quad carries it");
    ColourMap {
        size: (image.width, image.height),
        rgba8: image.rgba8.clone(),
        texture,
    }
}

/// Whether a colour-map texel `rgb` is a City Kit model's glass: its light
/// blue, blue well over red ([`GLASS_BLUE_OVER_RED`]) and bright
/// ([`GLASS_BLUE_MIN`]).
pub(crate) fn is_glass(rgb: [u8; 3]) -> bool {
    i32::from(rgb[2]) - i32::from(rgb[0]) > GLASS_BLUE_OVER_RED && rgb[2] > GLASS_BLUE_MIN
}

impl Model {
    /// The same model in another colour map, `texture` (one of its kit's
    /// colourways): every textured part drawn with it instead, its meshes
    /// shared.
    pub(crate) fn in_colourway(&self, texture: TextureHandle) -> Model {
        let mut model = self.clone();
        for part in &mut model.parts {
            if part.texture.is_some() {
                part.texture = Some(texture);
            }
        }
        model
    }

    /// The same model in its `paint`th paint ([`ModelPart::paints`]): every
    /// painted part drawn in that colour, as the model's own, its meshes
    /// shared.
    pub(crate) fn in_paint(&self, paint: usize) -> Model {
        let mut model = self.clone();
        for part in &mut model.parts {
            part.mesh = part.mesh_in(paint);
            part.paints = None;
        }
        model
    }
}

/// `rgba8`, an image `width` pixels wide, with the pixels of `swap`'s two
/// cells swapped. A cell past the image's edge is left as it is.
pub(crate) fn swap_cells(rgba8: &mut [u8], width: u32, swap: CellSwap) {
    let height = rgba8.len() as u32 / (4 * width.max(1));
    let [[ac, ar], [bc, br]] = swap.cells;
    let inside = |c: u32, r: u32| (c + 1) * swap.size <= width && (r + 1) * swap.size <= height;
    if !inside(ac, ar) || !inside(bc, br) {
        return;
    }
    let row_bytes = (swap.size * 4) as usize;
    for y in 0..swap.size {
        let start = |c: u32, r: u32| (((r * swap.size + y) * width + c * swap.size) * 4) as usize;
        let (a, b) = (start(ac, ar), start(bc, br));
        for i in 0..row_bytes {
            rgba8.swap(a + i, b + i);
        }
    }
}

/// `rgba8`, an image `width` pixels wide, with each of `fill`'s cells filled
/// with its colour (alpha kept). A cell past the image's edge is left as it
/// is.
pub(crate) fn fill_cells(rgba8: &mut [u8], width: u32, fill: CellFill) {
    let height = rgba8.len() as u32 / (4 * width.max(1));
    for ([c, r], [red, green, blue]) in fill.cells {
        if (c + 1) * fill.size > width || (r + 1) * fill.size > height {
            continue;
        }
        for y in r * fill.size..(r + 1) * fill.size {
            for x in c * fill.size..(c + 1) * fill.size {
                let i = ((y * width + x) * 4) as usize;
                rgba8[i..i + 3].copy_from_slice(&[red, green, blue]);
            }
        }
    }
}

/// [`load_painted_model`], its textures' colour atlas changed as `recolour`
/// says (cells swapped, or filled), if it says. A City Kit model's (`city`: its kit's colour map,
/// and whether it has windows) draws with its kit's colour map instead of
/// the placeholder it carries, its glass split off to glow as windows if it
/// has them ([`load_city_model`]).
#[allow(clippy::too_many_arguments)]
fn load_model_with(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
    fit: fn(&stickshift_assets::SceneAsset) -> Transform,
    paint: Option<Paint>,
    recolour: Option<Recolour>,
    city: Option<(&ColourMap, bool)>,
    black: Option<[f32; 3]>,
) -> Model {
    let asset = cache
        .load(renderer, path)
        .unwrap_or_else(|e| panic!("import model asset {path}: {e}"));

    let fit = fit(&asset.scene);
    let mut headlamp_points = Vec::new();
    let mut footprint = Vec2::ZERO;
    let mut top = CAR_BOTTOM;
    let mut parts = Vec::new();

    for (_, node) in asset.scene.mesh_nodes() {
        let mesh_idx = node
            .mesh
            .expect("mesh_nodes yields only mesh-bearing nodes");
        let mesh = &asset.scene.meshes[mesh_idx];
        let local = fit.to_matrix() * node.world;
        let points: Vec<Vec3> = mesh
            .positions
            .iter()
            .map(|p| local.transform_point3(Vec3::from_array(*p)))
            .collect();
        for p in &points {
            footprint = footprint.max(Vec2::new(p.x.abs(), p.z.abs()));
            top = top.max(p.y);
        }
        let glow = Glow::of_material(mesh.material_name.as_deref());
        let clearcoat = clearcoat_of_material(mesh.material_name.as_deref());
        if glow == Glow::Headlamp {
            // A fitted car faces `-Z`, so its headlamps are its lamps at negative
            // `z`: they place the headlight beams.
            headlamp_points.extend(points.iter().filter(|p| p.z < 0.0));
        }
        // Upload this mesh's base-color image, if it has one, so the textured
        // pipeline can sample it. A mesh with no texture stays `None` and is
        // drawn on the untextured pipeline.
        let texture = mesh.base_color.as_ref().map(|tex| {
            if let Some((colours, _)) = city {
                return colours.texture;
            }
            let swapped = recolour.map(|recolour| {
                let mut rgba8 = tex.rgba8.clone();
                match recolour {
                    Recolour::Swap(swap) => swap_cells(&mut rgba8, tex.width, swap),
                    Recolour::Fill(fill) => fill_cells(&mut rgba8, tex.width, fill),
                }
                rgba8
            });
            renderer.create_texture(&TextureData {
                width: tex.width,
                height: tex.height,
                rgba8: swapped.as_deref().unwrap_or(&tex.rgba8),
                color_space: ColorSpace::Srgb,
            })
        });

        let pieces = if matches!(glow, Glow::Headlamp | Glow::TailLight) {
            lamp_pieces(&mesh.indices, &points)
        } else if let (Some((colours, true)), true) = (city, texture.is_some()) {
            glass_pieces(
                &mesh.indices,
                &mesh.vertices,
                &mesh.layout,
                colours,
                &points,
            )
        } else {
            vec![LampPiece::whole(&points)]
        };
        // A tail light coloured per vertex gets a red lens; blacked out,
        // every part coloured per vertex is black.
        let lens = match black {
            Some(black) => with_color(&mesh.vertices, &mesh.layout, black),
            None => (glow == Glow::TailLight && texture.is_none())
                .then(|| with_color(&mesh.vertices, &mesh.layout, TAIL_LENS_COLOR))
                .flatten(),
        };
        // Bodywork coloured per vertex comes in each of the paint's colours.
        let paint = paint.filter(|paint| {
            texture.is_none() && mesh.material_name.as_deref() == Some(paint.material)
        });
        for piece in pieces {
            let vertices = lens.as_deref().unwrap_or(&mesh.vertices);
            let mesh_handle = match (&piece.indices, &lens) {
                (None, None) => asset.mesh_handles[mesh_idx],
                (None, Some(_)) => renderer.create_mesh(&MeshData {
                    vertices,
                    indices: &mesh.indices,
                    layout: mesh.layout.clone(),
                }),
                (Some(indices), _) => renderer.create_mesh(&MeshData {
                    vertices,
                    indices,
                    layout: mesh.layout.clone(),
                }),
            };
            // Some models share the headlamp material with lamps at the rear (the
            // sports car's reverse lights). Those stay unlit: the chase camera sits
            // behind every car, and white rear lamps would read as tail lights.
            let glow = if glow == Glow::Headlamp && piece.rear {
                Glow::None
            } else if piece.glass {
                Glow::Window
            } else {
                glow
            };
            // A tail-light piece split off between the corners is on the roof:
            // the police car's red roof lamp, which shares the tail lights'
            // material. It flashes with the roof bar's other lamps.
            let glow =
                if glow == Glow::TailLight && piece.corner.is_none() && piece.indices.is_some() {
                    Glow::Beacon(Beacon::Red)
                } else {
                    glow
                };
            let paints = paint.and_then(|paint| {
                let indices = piece.indices.as_deref().unwrap_or(&mesh.indices);
                let painted = paint
                    .colors
                    .map(|color| with_color(&mesh.vertices, &mesh.layout, color));
                painted.iter().all(Option::is_some).then(|| {
                    painted.map(|vertices| {
                        renderer.create_mesh(&MeshData {
                            vertices: &vertices.unwrap_or_default(),
                            indices,
                            layout: mesh.layout.clone(),
                        })
                    })
                })
            });
            parts.push(ModelPart {
                local,
                mesh: mesh_handle,
                texture,
                glow,
                corner: piece.corner,
                paints,
                clearcoat,
            });
        }
    }

    Model {
        parts,
        headlamps: lamp_centres(&headlamp_points),
        footprint,
        half_height: (top - CAR_BOTTOM) / 2.0,
    }
}

/// `vertices` laid out as `layout` with every vertex's colour (the
/// `Float32x3` attribute at location 2, as the untextured pipeline reads it) set
/// to `color`, or `None` if the layout has no such colour.
fn with_color(vertices: &[u8], layout: &VertexLayout, color: [f32; 3]) -> Option<Vec<u8>> {
    let attribute = layout
        .attributes
        .iter()
        .find(|a| a.location == 2 && a.format == VertexFormat::Float32x3)?;
    let (stride, offset) = (layout.stride as usize, attribute.offset as usize);
    if stride == 0 || offset + 12 > stride {
        return None;
    }
    let mut out = vertices.to_vec();
    for vertex in out.chunks_exact_mut(stride) {
        for (i, c) in color.iter().enumerate() {
            vertex[offset + 4 * i..offset + 4 * i + 4].copy_from_slice(&c.to_le_bytes());
        }
    }
    Some(out)
}

/// A piece of a lamp mesh: the triangles of one corner of the car, or of
/// neither.
struct LampPiece {
    /// The corner it is at, if any.
    corner: Option<Side>,
    /// Its triangles' indices, or `None` for the whole mesh.
    indices: Option<Vec<u32>>,
    /// Whether any of it is at the back half of the car.
    rear: bool,
    /// Whether it is a City Kit model's glass ([`glass_pieces`]).
    glass: bool,
}

impl LampPiece {
    /// The whole mesh, with its fitted vertex `points`, as one piece.
    fn whole(points: &[Vec3]) -> Self {
        Self {
            corner: None,
            indices: None,
            rear: points.iter().any(|p| p.z > 0.0),
            glass: false,
        }
    }
}

/// Split a textured mesh (its triangle `indices`, its `vertices` laid out as
/// `layout`, its colour map `texture`, its fitted vertex `points`) into its
/// glass and the rest, by the texel under each triangle's middle
/// ([`is_glass`]). A mesh that is all one or the other stays whole.
fn glass_pieces(
    indices: &[u32],
    vertices: &[u8],
    layout: &VertexLayout,
    texture: &ColourMap,
    points: &[Vec3],
) -> Vec<LampPiece> {
    let Some(uv) = layout
        .attributes
        .iter()
        .find(|a| a.format == VertexFormat::Float32x2)
    else {
        return vec![LampPiece::whole(points)];
    };
    let (stride, offset) = (layout.stride as usize, uv.offset as usize);
    let read = |i: u32| -> Option<[f32; 2]> {
        let at = i as usize * stride + offset;
        let bytes = vertices.get(at..at + 8)?;
        Some([
            f32::from_le_bytes(bytes[0..4].try_into().ok()?),
            f32::from_le_bytes(bytes[4..8].try_into().ok()?),
        ])
    };
    let (width, height) = (texture.size.0 as usize, texture.size.1 as usize);
    let texel = |[u, v]: [f32; 2]| -> [u8; 3] {
        let x = ((u.fract() + 1.0).fract() * width as f32) as usize;
        let y = ((v.fract() + 1.0).fract() * height as f32) as usize;
        let at = 4 * (y.min(height - 1) * width + x.min(width - 1));
        [
            texture.rgba8[at],
            texture.rgba8[at + 1],
            texture.rgba8[at + 2],
        ]
    };
    let (mut pane, mut rest) = (Vec::new(), Vec::new());
    for triangle in indices.chunks_exact(3) {
        let corners: Option<Vec<[f32; 2]>> = triangle.iter().map(|&i| read(i)).collect();
        let Some(corners) = corners else {
            return vec![LampPiece::whole(points)];
        };
        let middle = [
            (corners[0][0] + corners[1][0] + corners[2][0]) / 3.0,
            (corners[0][1] + corners[1][1] + corners[2][1]) / 3.0,
        ];
        if is_glass(texel(middle)) {
            pane.extend_from_slice(triangle);
        } else {
            rest.extend_from_slice(triangle);
        }
    }
    if pane.is_empty() || rest.is_empty() {
        return vec![LampPiece {
            glass: !pane.is_empty(),
            ..LampPiece::whole(points)
        }];
    }
    [(rest, false), (pane, true)]
        .into_iter()
        .map(|(indices, glass)| LampPiece {
            corner: None,
            indices: Some(indices),
            rear: false,
            glass,
        })
        .collect()
}

/// Split a lamp mesh (its triangle `indices`, its fitted vertex `points`) into
/// its corners, front left and right and rear left and right, and whatever
/// is in between (a police car's roof bar), by where each triangle's middle
/// is. A triangle is at a corner when it is at least [`CORNER_LAMP_SHARE`] of
/// the car's half length from its middle. A mesh that is all one piece stays
/// whole.
///
/// The front and the rear corners on a side are pieces of their own: a model
/// whose headlamp material covers its reverse lights too (the sports car's)
/// has its rear ones go dark, and the front ones lit.
fn lamp_pieces(indices: &[u32], points: &[Vec3]) -> Vec<LampPiece> {
    let corner_z = CORNER_LAMP_SHARE * CAR_LEN / 2.0;
    let mut sorted: [Vec<u32>; 5] = Default::default();
    for triangle in indices.chunks_exact(3) {
        let middle = triangle.iter().map(|&i| points[i as usize]).sum::<Vec3>() / 3.0;
        let bin = match (middle.z.abs() >= corner_z, middle.x < 0.0, middle.z > 0.0) {
            (true, true, false) => 0,
            (true, false, false) => 1,
            (true, true, true) => 2,
            (true, false, true) => 3,
            (false, _, _) => 4,
        };
        sorted[bin].extend_from_slice(triangle);
    }
    if sorted[4].len() == indices.len() {
        return vec![LampPiece::whole(points)];
    }
    let corners = [
        Some(Side::Left),
        Some(Side::Right),
        Some(Side::Left),
        Some(Side::Right),
        None,
    ];
    sorted
        .into_iter()
        .zip(corners)
        .filter(|(indices, _)| !indices.is_empty())
        .map(|(indices, corner)| LampPiece {
            corner,
            rear: indices.iter().any(|&i| points[i as usize].z > 0.0),
            indices: Some(indices),
            glass: false,
        })
        .collect()
}

/// The centres of a pair of lamps, left then right: the middle of the bounding
/// box of the points on each side of `x = 0` (a fitted car is centred on it).
/// A side with no points has no lamp.
fn lamp_centres(points: &[Vec3]) -> Vec<Vec3> {
    let centre = |side: &dyn Fn(f32) -> bool| {
        let (min, max) = points.iter().filter(|p| side(p.x)).fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), p| (min.min(*p), max.max(*p)),
        );
        (min.x <= max.x).then(|| (min + max) * 0.5)
    };
    [centre(&|x| x < 0.0), centre(&|x| x >= 0.0)]
        .into_iter()
        .flatten()
        .collect()
}

/// The `(min, max)` corners of a scene's world-space bounding box, over every
/// mesh-node's baked vertices: what the fit functions size and place a model by.
pub(crate) fn scene_bounds(scene: &stickshift_assets::SceneAsset) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for (_, node) in scene.mesh_nodes() {
        let mesh = &scene.meshes[node.mesh.expect("mesh node has a mesh")];
        for p in &mesh.positions {
            let w = node.world.transform_point3(Vec3::from_array(*p));
            min = min.min(w);
            max = max.max(w);
        }
    }
    (min, max)
}

/// Compute the transform that fits one of the city's models: [`CITY_KIT_SCALE`]
/// for every kit, so its models keep their sizes against each other (a house
/// beside a factory beside a tower), centred in `X`/`Z`, with its **underside
/// at the model origin** so the spawn transform drops its base onto the
/// ground. No rotation: it keeps its authored upright orientation.
pub(crate) fn city_fit(scene: &stickshift_assets::SceneAsset) -> Transform {
    let (min, max) = scene_bounds(scene);
    let scale = CITY_KIT_SCALE;

    // Pivot at the footprint center / underside → origin, so `base = 0`, centered.
    let pivot = Vec3::new((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
    Transform {
        position: -(pivot * scale),
        rotation: Quat::IDENTITY,
        scale: Vec3::splat(scale),
    }
}

/// Compute the transform that fits the wall section: a uniform scale so its
/// length is [`WALL_LENGTH`], turned a quarter so its length runs along the road
/// (a placement's `-Z`), centred, with its underside at the model origin so
/// the spawn transform stands it on the ground.
pub(crate) fn wall_fit(scene: &stickshift_assets::SceneAsset) -> Transform {
    let (min, max) = scene_bounds(scene);
    let length = (max.x - min.x).max(f32::EPSILON);
    let scale = WALL_LENGTH / length;
    let rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    let pivot = Vec3::new((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
    Transform {
        position: -(rotation * (pivot * scale)),
        rotation,
        scale: Vec3::splat(scale),
    }
}

/// The transform that fits the exit sign's model ([`crate::config::SIGN_ASSET`])
/// to the road: stretched by [`SIGN_SCALE`] along its own axes, its base on
/// the deck, and turned a quarter so its span runs across the road and its
/// panels face back down it, toward the cars coming.
pub(crate) fn sign_fit(scene: &stickshift_assets::SceneAsset) -> Transform {
    let (min, _) = scene_bounds(scene);
    let scale = Vec3::from(SIGN_SCALE);
    let rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    Transform {
        position: -(rotation * (Vec3::new(0.0, min.y, 0.0) * scale)),
        rotation,
        scale,
    }
}

/// Compute the transform that fits an imported car model to the road: a uniform
/// scale so its longer horizontal extent is [`CAR_LEN`], a [`CAR_YAW`] rotation so
/// it faces the travel direction, and a translation centering it in `X`/`Z` with
/// its underside at [`CAR_BOTTOM`]. Robust to any model's authored scale /
/// orientation, since it works from the baked world-space bounds of the geometry.
pub(crate) fn fit_transform(scene: &stickshift_assets::SceneAsset) -> Transform {
    fit_to_length(scene, CAR_LEN)
}

/// [`fit_transform`] for the ambulance: a van, fitted to
/// [`AMBULANCE_LEN`] nose to tail.
pub(crate) fn ambulance_fit(scene: &stickshift_assets::SceneAsset) -> Transform {
    fit_to_length(scene, AMBULANCE_LEN)
}

/// [`fit_transform`] for a model built at its size in world units, its front
/// toward +Z (a long vehicle): drawn as it is, turned to face down the road,
/// centred, its underside on the road.
pub(crate) fn as_built_fit(scene: &stickshift_assets::SceneAsset) -> Transform {
    let (min, max) = scene_bounds(scene);
    let rotation = Quat::from_rotation_y(CAR_YAW);
    let pivot = Vec3::new((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
    Transform {
        position: -(rotation * pivot) + Vec3::new(0.0, CAR_BOTTOM, 0.0),
        rotation,
        scale: Vec3::ONE,
    }
}

/// [`fit_transform`], the longer horizontal extent `length`.
fn fit_to_length(scene: &stickshift_assets::SceneAsset, length: f32) -> Transform {
    let (min, max) = scene_bounds(scene);
    let size = max - min;
    let horizontal = size.x.max(size.z).max(f32::EPSILON);
    let scale = length / horizontal;
    let rotation = Quat::from_rotation_y(CAR_YAW);

    // Pivot: footprint center in X/Z, underside in Y. Scaling + rotating about the
    // pivot keeps the car centered and level; then lift the underside to CAR_BOTTOM.
    let pivot = Vec3::new((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
    let translation = -(rotation * (pivot * scale)) + Vec3::new(0.0, CAR_BOTTOM, 0.0);

    Transform {
        position: translation,
        rotation,
        scale: Vec3::splat(scale),
    }
}

/// Import a **single-mesh textured** glTF (a unit quad whose material carries an
/// embedded base-color PNG, such as the asphalt road tile) and return
/// `(mesh handle, base-color texture handle)`.
///
/// The importer packs the quad on the `[pos,normal,uv]` textured layout and
/// `AssetCache::load` uploads it as a textured mesh (one handle); the decoded
/// base-color RGBA8 is handed straight to `create_texture`. Parsed + uploaded once;
/// the mesh's node transform is identity (the quad is a unit tile
/// placed/scaled by the caller's transform), so only its handle is needed.
pub(crate) fn load_textured_mesh(
    cache: &mut AssetCache,
    renderer: &mut dyn Renderer,
    path: &str,
) -> (MeshHandle, TextureHandle) {
    let asset = cache
        .load(renderer, path)
        .unwrap_or_else(|e| panic!("import textured asset {path}: {e}"));

    // A single-mesh glTF; grab its uploaded handle and its base-color image.
    let mesh = *asset
        .mesh_handles
        .first()
        .expect("textured asset has one uploaded mesh");
    let base_color = asset.scene.meshes[0]
        .base_color
        .as_ref()
        .expect("textured mesh carries a base-color texture");
    let texture = renderer.create_texture(&TextureData {
        width: base_color.width,
        height: base_color.height,
        rgba8: &base_color.rgba8,
        color_space: ColorSpace::Srgb,
    });
    (mesh, texture)
}

/// Pick one of `models` by index, falling back to the first model when the index
/// is out of range (so a stale/oversized variant never panics). `None` only when
/// there are no models at all.
pub(crate) fn pick_model(models: &[Model], i: usize) -> Option<&Model> {
    models.get(i).or_else(|| models.first())
}

/// The untextured `[pos,normal,color]` layout (36-byte stride) every procedural
/// mesh uses — the same layout the untextured Phong pipeline binds.
pub(crate) fn color_layout() -> VertexLayout {
    stickshift_assets::render_vertex_layout()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_root::asset_path;
    use crate::config::{
        CAR_PAINTS, CAR_PAINT_CELLS, PLAYER_CAR_ASSET, RIVAL_ATLAS_CELL, RIVAL_SWAP_CELLS,
    };

    /// The colour of the pixel in the middle of cell (`column`, `row`) of an
    /// atlas `width` pixels wide in cells of `size`.
    fn cell_colour(rgba8: &[u8], width: u32, size: u32, [column, row]: [u32; 2]) -> [u8; 3] {
        let (x, y) = (column * size + size / 2, row * size + size / 2);
        let i = ((y * width + x) * 4) as usize;
        [rgba8[i], rgba8[i + 1], rgba8[i + 2]]
    }

    #[test]
    fn swapping_two_cells_swaps_their_pixels_and_nothing_else() {
        // A 4 x 3 atlas of 2-pixel cells, each pixel its own value.
        let (width, height) = (8u32, 6u32);
        let image: Vec<u8> = (0..width * height * 4).map(|i| (i % 251) as u8).collect();
        let swap = CellSwap {
            cells: [[0, 0], [3, 2]],
            size: 2,
        };
        let mut swapped = image.clone();
        swap_cells(&mut swapped, width, swap);
        let at = |x: u32, y: u32| ((y * width + x) * 4) as usize;
        for y in 0..height {
            for x in 0..width {
                let (from_x, from_y) = match (x / 2, y / 2) {
                    (0, 0) => (x + 6, y + 4),
                    (3, 2) => (x - 6, y - 4),
                    _ => (x, y),
                };
                assert_eq!(
                    swapped[at(x, y)..at(x, y) + 4],
                    image[at(from_x, from_y)..at(from_x, from_y) + 4],
                    "pixel {x}, {y}"
                );
            }
        }
        // A cell off the image leaves it as it was.
        let mut untouched = image.clone();
        swap_cells(
            &mut untouched,
            width,
            CellSwap {
                cells: [[0, 0], [4, 0]],
                size: 2,
            },
        );
        assert_eq!(untouched, image);
    }

    #[test]
    fn each_paint_fills_the_cars_bodywork_and_stripes_and_nothing_else() {
        let scene = crate::files::import(&asset_path(PLAYER_CAR_ASSET)).expect("import");
        let atlas = scene
            .meshes
            .iter()
            .find_map(|mesh| mesh.base_color.as_ref())
            .expect("the car's colour atlas");
        let [body, stripes] = CAR_PAINT_CELLS;
        let colour = |rgba8: &[u8], cell| cell_colour(rgba8, atlas.width, RIVAL_ATLAS_CELL, cell);
        let mut swapped = atlas.rgba8.clone();
        swap_cells(
            &mut swapped,
            atlas.width,
            CellSwap {
                cells: RIVAL_SWAP_CELLS,
                size: RIVAL_ATLAS_CELL,
            },
        );
        for paint in &CAR_PAINTS[1..] {
            let (bodywork, stripe) = paint.colours.expect("a paint of its own");
            let mut painted = atlas.rgba8.clone();
            fill_cells(
                &mut painted,
                atlas.width,
                CellFill {
                    cells: [(body, bodywork), (stripes, stripe)],
                    size: RIVAL_ATLAS_CELL,
                },
            );
            assert_eq!(colour(&painted, body), bodywork, "{}", paint.name);
            assert_eq!(colour(&painted, stripes), stripe, "{}", paint.name);
            let changed = painted
                .chunks_exact(4)
                .zip(atlas.rgba8.chunks_exact(4))
                .enumerate()
                .filter(|(_, (a, b))| a != b)
                .map(|(i, _)| {
                    let (x, y) = (i as u32 % atlas.width, i as u32 / atlas.width);
                    [x / RIVAL_ATLAS_CELL, y / RIVAL_ATLAS_CELL]
                });
            for cell in changed {
                assert!(CAR_PAINT_CELLS.contains(&cell), "{cell:?} changed");
            }
            // The last, hidden, is the rival's.
            if paint.hidden {
                assert_eq!(painted, swapped, "the rival's paint");
            }
        }
    }

    #[test]
    fn the_rival_is_the_players_car_black_with_a_yellow_stripe() {
        let scene = crate::files::import(&asset_path(PLAYER_CAR_ASSET)).expect("import");
        let atlas = scene
            .meshes
            .iter()
            .find_map(|mesh| mesh.base_color.as_ref())
            .expect("the car's colour atlas");
        let swap = CellSwap {
            cells: RIVAL_SWAP_CELLS,
            size: RIVAL_ATLAS_CELL,
        };
        let [body, stripe] = RIVAL_SWAP_CELLS;
        let colour = |rgba8: &[u8], cell| cell_colour(rgba8, atlas.width, RIVAL_ATLAS_CELL, cell);
        let (yellow, black) = (colour(&atlas.rgba8, body), colour(&atlas.rgba8, stripe));
        // The player's car: yellow, with black stripes.
        assert!(
            yellow[0] > 180 && yellow[1] > 120 && yellow[2] < 40,
            "{yellow:?}"
        );
        assert!(black.iter().all(|c| *c < 50), "{black:?}");
        // The rival's: the other way round.
        let mut rival = atlas.rgba8.clone();
        swap_cells(&mut rival, atlas.width, swap);
        assert_eq!(colour(&rival, body), black);
        assert_eq!(colour(&rival, stripe), yellow);
        // The rest as it was: its windows, trim and wheels (whose black is
        // the same as the stripes', in a cell of its own).
        let changed = rival
            .chunks_exact(4)
            .zip(atlas.rgba8.chunks_exact(4))
            .enumerate()
            .filter(|(_, (a, b))| a != b)
            .map(|(i, _)| {
                let (x, y) = (i as u32 % atlas.width, i as u32 / atlas.width);
                [x / RIVAL_ATLAS_CELL, y / RIVAL_ATLAS_CELL]
            });
        for cell in changed {
            assert!(RIVAL_SWAP_CELLS.contains(&cell), "{cell:?} changed");
        }
        for wheel in [[2, 23], [3, 23]] {
            assert_eq!(colour(&rival, wheel), colour(&atlas.rgba8, wheel));
        }
    }
}
