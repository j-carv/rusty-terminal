//! Glue between the VT handler and the image store: DCS (sixel) and APC (kitty) strings, the
//! queries that tell a program what is supported, and the device attributes reply.

use super::parser::Params;
use crate::core::grid::Grid;

const DA1_PLAIN: &[u8] = b"\x1b[?62;22c";
/// DA1 with attribute 4: the terminal draws sixel graphics.
const DA1_SIXEL: &[u8] = b"\x1b[?62;4;22c";

impl Grid {
    /// DA1: 62 (VT220 level), 4 (sixel, when images are on) and 22 (ANSI color).
    pub(crate) fn primary_device_attributes(&mut self) {
        let reply = if self.gfx.is_enabled() {
            DA1_SIXEL
        } else {
            DA1_PLAIN
        };
        self.pending_responses.extend_from_slice(reply);
    }

    /// `CSI ? Pi ; Pa ; Pv S`: XTSMGRAPHICS (color registers, sixel geometry).
    pub(crate) fn graphics_attribute_query(&mut self, params: &Params) {
        if !self.gfx.is_enabled() {
            return;
        }
        let reply = self
            .gfx
            .report_graphics_attribute(params.raw(0), params.raw(1));
        self.pending_responses.extend_from_slice(&reply);
    }

    /// `DCS P1 ; P2 ; P3 q` starts a sixel image; every other DCS is ignored.
    pub(crate) fn graphics_dcs_hook(&mut self, params: &Params, inter: &[u8], action: u8) {
        if inter.is_empty() && action == b'q' {
            self.gfx.sixel_start(params.raw(1));
        }
    }

    pub(crate) fn graphics_dcs_unhook(&mut self) {
        let anchor = self.gfx_anchor();
        let out = self.gfx.sixel_end(&anchor);
        self.gfx_apply(out);
    }

    pub(crate) fn graphics_apc_end(&mut self, cancelled: bool) {
        if cancelled {
            self.gfx.apc_cancel();
            return;
        }
        let anchor = self.gfx_anchor();
        let out = self.gfx.apc_end(&anchor);
        self.gfx_apply(out);
    }
}
