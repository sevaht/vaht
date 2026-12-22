//! One panel's pixels, as the renderer takes them.
//!
//! A [`Panel`] paints into its own pixmap; [`PanelTexture`] takes the
//! pixels as an owned [`PanelImage`], only when the panel painted anew, and
//! says where the renderer is to draw it. Any other pixmap vaht paints (a
//! frame's corner arc) goes through it the same way.

use smithay::backend::renderer::element::{Id, Kind};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size};
use vaht_ui::{Panel, PanelContent, Pixmap};

use super::{ImageBytes, PanelImage, PanelPlacement, SceneItem};

/// A panel's pixels, owned, and where they are drawn.
#[derive(Debug)]
pub(crate) struct PanelTexture {
    /// What the renderer knows the panel by.
    id: Id,
    /// The pixels, once the panel has painted.
    image: Option<PanelImage>,
    /// The size the pixels are drawn at, in logical pixels.
    ///
    /// A panel painted at a larger scale has more pixels than that, and is
    /// drawn at its size.
    logical_size: Size<i32, Logical>,
}

impl PanelTexture {
    /// Creates an empty texture.
    pub(crate) fn new() -> Self {
        Self {
            id: Id::new(),
            image: None,
            logical_size: Size::from((1, 1)),
        }
    }

    /// Takes `panel`'s pixels if they are newer than the last taken.
    ///
    /// They are drawn at the panel's size, whatever scale they were painted
    /// at.
    pub(crate) fn upload<Content: PanelContent>(&mut self, panel: &Panel<Content>) {
        if let Some(pixels) = panel.pixels() {
            let size = panel.size();
            let logical = (
                i32::try_from(size.width).expect("a panel is far narrower than i32::MAX"),
                i32::try_from(size.height).expect("a panel is far shorter than i32::MAX"),
            );
            self.upload_sized(pixels, logical.into(), panel.generation());
        }
    }

    /// Takes `pixels`, of `generation`, unless that generation is the last one
    /// taken.
    ///
    /// They are drawn a pixel to a logical pixel.
    pub(crate) fn upload_pixels(&mut self, pixels: &Pixmap, generation: u64) {
        let logical = (
            i32::try_from(pixels.width()).expect("a pixmap is far narrower than i32::MAX"),
            i32::try_from(pixels.height()).expect("a pixmap is far shorter than i32::MAX"),
        );
        self.upload_sized(pixels, logical.into(), generation);
    }

    /// Takes `pixels`, of `generation`, to be drawn `logical` large, unless
    /// that generation is the last one taken.
    pub(crate) fn upload_sized(
        &mut self,
        pixels: &Pixmap,
        logical: Size<i32, Logical>,
        generation: u64,
    ) {
        self.logical_size = logical;
        if self.is_taken(generation) {
            return;
        }
        self.image = Some(PanelImage::from_pixmap(&self.id, generation, pixels));
    }

    /// Takes `pixels`, of `generation`, to be drawn `logical` large, unless
    /// that generation is the last one taken.
    pub(crate) fn upload_bytes(
        &mut self,
        ImageBytes { size, bytes }: ImageBytes,
        logical: Size<i32, Logical>,
        generation: u64,
    ) {
        self.logical_size = logical;
        if self.is_taken(generation) {
            return;
        }
        self.image = Some(PanelImage::from_bytes(&self.id, generation, size, bytes));
    }

    /// Returns whether the pixels of `generation` are the ones held.
    fn is_taken(&self, generation: u64) -> bool {
        self.image
            .as_ref()
            .is_some_and(|image| image.generation() == generation)
    }

    /// Returns where the pixels are drawn with their top-left corner at
    /// `location`, at opacity `alpha`.
    ///
    /// `alpha` is 0.0 to 1.0; none before the first upload.
    pub(crate) fn placement(
        &self,
        location: Point<i32, Logical>,
        scale: Scale<f64>,
        alpha: f32,
    ) -> Option<PanelPlacement> {
        let image = self.image.clone()?;
        let location: Point<i32, Physical> = location.to_physical_precise_round(scale);
        let pixels = image.size();
        Some(PanelPlacement {
            image,
            location: location.to_f64(),
            alpha: Some(alpha),
            // All of the pixels, drawn the size they are meant to be.
            source_area: Some(Rectangle::from_size(
                Size::<i32, Logical>::from((pixels.w, pixels.h)).to_f64(),
            )),
            size: Some(self.logical_size),
            kind: Kind::Unspecified,
            region: None,
        })
    }

    /// Returns the item that draws `source` of the pixels (in pixels) at
    /// `area`, known to the renderer as `id`.
    ///
    /// A region of pixels the frame draws elsewhere too. None before the first
    /// upload.
    pub(crate) fn region_item(
        &self,
        area: Rectangle<i32, Logical>,
        source: Rectangle<f64, Logical>,
        (scale, id): (Scale<f64>, &Id),
    ) -> Option<SceneItem> {
        let image = self.image.clone()?;
        let location: Point<i32, Physical> = area.loc.to_physical_precise_round(scale);
        Some(SceneItem::Panel(PanelPlacement {
            image,
            location: location.to_f64(),
            alpha: Some(1.0),
            source_area: Some(source),
            size: Some(area.size),
            kind: Kind::Unspecified,
            region: Some(id.clone()),
        }))
    }

    /// Returns the item that draws the pixels with their top-left corner at
    /// `location`, at opacity `alpha`.
    ///
    /// `alpha` is 0.0 to 1.0; none before the first upload.
    pub(crate) fn item(
        &self,
        location: Point<i32, Logical>,
        scale: Scale<f64>,
        alpha: f32,
    ) -> Option<SceneItem> {
        self.placement(location, scale, alpha).map(SceneItem::Panel)
    }
}
