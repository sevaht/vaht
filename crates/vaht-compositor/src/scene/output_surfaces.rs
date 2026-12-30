//! The client surfaces an output shows, and what they are told of its frames.
//!
//! [`OutputSurfaces`] finds them once for all that a frame drawn on the output
//! has them told: which buffers suit it, and when it showed.

use smithay::backend::renderer::element::{
    RenderElementStates, default_primary_scanout_output_compare,
};
use smithay::desktop::utils::{
    OutputPresentationFeedback, send_dmabuf_feedback_surface_tree,
    surface_presentation_feedback_flags_from_states, surface_primary_scanout_output,
    take_presentation_feedback_surface_tree, update_surface_primary_scanout_output,
    with_surfaces_surface_tree,
};
use smithay::desktop::{PopupManager, layer_map_for_output};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::xwayland::X11Surface;

use super::{Scene, SurfaceDmabufFeedback};
use crate::outputs::Outputs;
use crate::xwayland::XwaylandServer;

/// The surfaces of the clients an output may show.
#[derive(Debug)]
pub(crate) struct OutputSurfaces<'output> {
    /// The output.
    output: &'output Output,
    /// The root surfaces, each with its subsurfaces beneath it.
    roots: Vec<WlSurface>,
    /// The root surfaces of the windows shown that do not reach the output.
    elsewhere: Vec<WlSurface>,
}

impl<'output> OutputSurfaces<'output> {
    /// Finds the surfaces `output` may show of `scene`.
    ///
    /// They are the windows that reach it and X programs' menus, the output's
    /// layer surfaces, their popups, and while locked only the output's lock
    /// surface.
    pub(super) fn of(scene: &Scene<'_>, output: &'output Output) -> Self {
        let mut surfaces = Self {
            output,
            roots: Vec::new(),
            elsewhere: Vec::new(),
        };
        let area = Outputs::geometry(output);
        let is_locked = scene.drawn.lock.is_locked();
        for (window, toplevel) in scene.windows() {
            let Some(root) = toplevel.wl_surface() else {
                continue;
            };
            if !Scene::reaches(window, toplevel, area) {
                surfaces.elsewhere.push(root);
            } else if !is_locked {
                surfaces.roots.push(root);
            }
        }
        if is_locked {
            surfaces
                .roots
                .extend(scene.drawn.lock.surface_on(output).cloned());
            return surfaces;
        }
        let roots = &mut surfaces.roots;
        roots.extend(
            scene
                .drawn
                .xwayland
                .into_iter()
                .flat_map(XwaylandServer::unmanaged)
                .filter_map(X11Surface::wl_surface),
        );
        roots.extend(
            layer_map_for_output(output)
                .layers()
                .map(|layer| layer.wl_surface().clone()),
        );
        let popups: Vec<WlSurface> = roots
            .iter()
            .flat_map(PopupManager::popups_for_surface)
            .map(|(popup, _)| popup.wl_surface().clone())
            .collect();
        roots.extend(popups);
        surfaces
    }

    /// Takes the presentation feedback of the surfaces the output shows best.
    ///
    /// It is taken after a frame was drawn on it with the elements `states`.
    ///
    /// The backend sends it when the frame shows. A surface on two outputs is
    /// told of the one showing most of it.
    pub(crate) fn presentation_feedback(
        &self,
        states: &RenderElementStates,
    ) -> OutputPresentationFeedback {
        // The output lets go of a window that left it only when told of the
        // frame without it. Else the window stays its own: paced by it, and
        // told of no frame shown on the output it went to.
        for root in self.roots.iter().chain(&self.elsewhere) {
            with_surfaces_surface_tree(root, |surface, data| {
                update_surface_primary_scanout_output(
                    surface,
                    self.output,
                    data,
                    None,
                    states,
                    default_primary_scanout_output_compare,
                );
            });
        }
        let mut feedback = OutputPresentationFeedback::new(self.output);
        for root in &self.roots {
            take_presentation_feedback_surface_tree(
                root,
                &mut feedback,
                surface_primary_scanout_output,
                |surface, _| surface_presentation_feedback_flags_from_states(surface, None, states),
            );
        }
        feedback
    }

    /// Tells each surface shown mostly on the output which buffers suit it
    /// now (`linux-dmabuf` feedback). The feedback is deliberately the same
    /// for every surface and every frame, even when a framebuffer could not be
    /// scanned out: a fullscreen game keeps drawing scanout-friendly buffers,
    /// and vaht still composites any buffer whose format it can render.
    pub(crate) fn send_dmabuf_feedback(&self, feedback: &SurfaceDmabufFeedback) {
        for root in &self.roots {
            send_dmabuf_feedback_surface_tree(
                root,
                self.output,
                surface_primary_scanout_output,
                |_, _| &feedback.feedback,
            );
        }
    }
}
