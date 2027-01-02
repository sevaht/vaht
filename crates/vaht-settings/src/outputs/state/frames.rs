//! The window frames the outputs are pictured in: each in the style its
//! output uses, as vaht paints it.
//!
//! Both looks of each, with the focus and without, are asked for ahead, so
//! selecting an output changes its look at once. What was painted last stays
//! until what takes its place arrives, so nothing flickers.

use gtk::gdk;
use vaht_ipc::{
    AreaDescription, ConfigEdit, FramePreviewRequest, ResolvedStyleVariant, StyleVariantName,
};
use vaht_settings_model::outputs::OutlineNow;

use super::super::link::{Command, Link};
use super::Outputs;

/// A frame vaht painted, around an output's wallpaper.
#[derive(Debug, Clone, PartialEq)]
pub struct FramePicture {
    /// It, clear where the wallpaper goes.
    pub texture: gdk::Texture,
    /// How large it is, in logical pixels.
    pub size: [u32; 2],
    /// Where the wallpaper goes in it, in logical pixels.
    pub content: AreaDescription,
    /// The smallest it can be with nothing left out, in logical pixels.
    pub complete_size: [u32; 2],
}

impl FramePicture {
    /// Returns whether it leaves the output it is drawn around recognizable.
    fn leaves_room(&self) -> bool {
        FramePreviewRequest::leaves_room(self.size[1], self.content.height)
    }
}

/// An output to draw a frame around, as large as the picture has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FramePlace {
    /// The output, by connector.
    pub(crate) connector: String,
    /// How large it is drawn, or has to be, in pixels of the window.
    pub(crate) size: [u32; 2],
}

/// The frames wanted, and those vaht has painted.
#[derive(Debug, Default)]
pub(super) struct Frames(Vec<Frame>);

/// One frame wanted.
#[derive(Debug)]
struct Frame {
    /// What vaht was asked for.
    asked: FramePreviewRequest,
    /// It, or what is shown in its place until it is painted; none if there is
    /// nothing to show, or it cannot be painted.
    picture: Option<FramePicture>,
    /// Whether vaht has yet to say it is painted, or cannot be.
    is_awaited: bool,
}

impl Frame {
    /// Returns whether it has yet to be painted and nothing stands in for it.
    const fn is_missing(&self) -> bool {
        self.is_awaited && self.picture.is_none()
    }
}

impl Frames {
    /// Wants `wanted` and nothing else, and returns those to ask vaht for.
    fn want(&mut self, wanted: Vec<FramePreviewRequest>) -> Vec<FramePreviewRequest> {
        let mut before = std::mem::take(&mut self.0);
        let mut to_ask = Vec::new();
        for asked in wanted {
            if let Some(index) = before.iter().position(|frame| frame.asked == asked) {
                self.0.push(before.swap_remove(index));
                continue;
            }
            let stand_in = before.iter().find(|frame| {
                frame.asked.output == asked.output && frame.asked.is_focused == asked.is_focused
            });
            to_ask.push(asked.clone());
            self.0.push(Frame {
                picture: stand_in.and_then(|frame| frame.picture.clone()),
                is_awaited: true,
                asked,
            });
        }
        to_ask
    }

    /// Takes `picture` as what vaht painted for `asked`; none if it cannot
    /// paint that. One no longer wanted is dropped.
    pub(super) fn painted(&mut self, asked: &FramePreviewRequest, picture: Option<FramePicture>) {
        if let Some(frame) = self.0.iter_mut().find(|frame| frame.asked == *asked) {
            frame.picture = picture;
            frame.is_awaited = false;
        }
    }

    /// Returns the frame around `output`, looking focused or not.
    fn around(&self, output: &str, is_focused: bool) -> Option<&Frame> {
        self.0.iter().find(|frame| {
            frame.asked.output.as_deref() == Some(output) && frame.asked.is_focused == is_focused
        })
    }
}

impl<L: Link> Outputs<L> {
    /// Asks vaht for the frames around the outputs at `places`, with `scale`
    /// pixels to one of the window's, that it has not been asked for.
    ///
    /// The window calls it after each change, as it does
    /// [`Outputs::ask_for_shown_options`].
    pub(crate) fn ask_for_frames(&mut self, places: &[FramePlace], scale: f64) {
        let workspace = self.pictured_workspace();
        let look = self.model.shown_look_with_variants();
        let wanted = places
            .iter()
            .flat_map(|place| {
                let ResolvedStyleVariant {
                    name: StyleVariantName { style, .. },
                    style_options,
                    ..
                } = look.shown_on(&place.connector, workspace).choice;
                [true, false].map(|is_focused| FramePreviewRequest {
                    style: Some(style.clone()),
                    style_options: style_options.clone(),
                    output: Some(place.connector.clone()),
                    title: place.connector.clone(),
                    size: place.size,
                    scale,
                    is_focused,
                })
            })
            .collect();
        for asked in self.frames.want(wanted) {
            self.link.send(Command::PaintFrame(Box::new(asked)));
        }
    }

    /// Asks vaht again for every frame shown: the configuration changed, maybe
    /// a style's file or the titlebar's buttons.
    pub(super) fn paint_frames_again(&self) {
        for frame in &self.frames.0 {
            self.link
                .send(Command::PaintFrame(Box::new(frame.asked.clone())));
        }
    }

    /// Returns the frame to draw around the output on `connector`: with the
    /// focus if it is the one selected.
    ///
    /// None while vaht has painted none, if it cannot, and if the style's would
    /// hide the output.
    pub(crate) fn frame_around(&self, connector: &str) -> Option<&FramePicture> {
        self.frames
            .around(connector, self.output() == Some(connector))
            .and_then(|frame| frame.picture.as_ref())
            .filter(|frame| frame.leaves_room())
    }

    /// Returns how large each output with a frame has to be drawn for the frame
    /// to have everything, looking focused or not.
    pub(crate) fn complete_places(&self) -> Vec<FramePlace> {
        let mut places: Vec<FramePlace> = Vec::new();
        for frame in &self.frames.0 {
            let (Some(connector), Some(picture)) = (&frame.asked.output, &frame.picture) else {
                continue;
            };
            let [width, height] = picture.complete_size;
            if let Some(place) = places
                .iter_mut()
                .find(|place| place.connector == *connector)
            {
                place.size = [place.size[0].max(width), place.size[1].max(height)];
            } else {
                places.push(FramePlace {
                    connector: connector.clone(),
                    size: picture.complete_size,
                });
            }
        }
        places
    }

    /// Returns whether vaht has yet to paint a frame it was asked for.
    pub(crate) fn awaits_frames(&self) -> bool {
        self.frames.0.iter().any(|frame| frame.is_awaited)
    }

    /// Has the picture outline the selected output's frame, or not.
    pub(crate) fn set_outlined(&mut self, outlines: bool) {
        if outlines == self.model.outlines_selected() {
            return;
        }
        let path = OutlineNow::path();
        let edit = if outlines {
            ConfigEdit::Set {
                path,
                value: true.into(),
            }
        } else {
            // Its default.
            ConfigEdit::Unset { path }
        };
        self.send_settings(vec![edit]);
    }

    /// Returns whether the output on `connector` has a line around it: the
    /// selected one if the settings ask for that, or if it has no frame to
    /// look focused.
    ///
    /// One whose first frame is on its way has none, as it would show only
    /// until that arrives.
    pub(super) fn is_outlined(&self, connector: &str) -> bool {
        let has_no_frame = || {
            self.frame_around(connector).is_none()
                && !self
                    .frames
                    .around(connector, true)
                    .is_some_and(Frame::is_missing)
        };
        self.output() == Some(connector) && (self.model.outlines_selected() || has_no_frame())
    }
}
