use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub fn right(self) -> f32 { self.x + self.w }
    pub fn center_y(&self) -> f32 { self.y + self.h * 0.5 }
    pub fn bottom(self) -> f32 { self.y + self.h }
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

#[derive(Debug, Clone, Default, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextAlign { #[default] Left, Center, Right }

#[derive(Debug, Clone, Default, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FontClass { #[default] Sans, Serif, Mono }


#[derive(Debug, Clone)]
pub struct TranslationOverlaySession {
    pub image_width: u32,
    pub image_height: u32,
    pub dpi_scale: f32,

    pub original_image: Arc<RgbaImage>,
    pub inpainted_image: Arc<RgbaImage>,
    pub rendered_image: Arc<RgbaImage>,

    pub view_mode: OverlayViewMode,

    pub paragraphs: Vec<ParagraphBlock>,

    pub selection: Option<TextSelection>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayViewMode {
    Translated,
    Original,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParagraphBlock {
    pub id: u32,
    pub source_bbox: RectF,
    pub render_bbox: RectF,

    pub source_lines: Vec<SourceLineSpan>,
    pub source_text: String,
    pub translated_text: String,

    pub style: ParagraphStyle,

    pub glyph_hitboxes: Vec<CharHitBox>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceLineSpan {
    pub bbox: RectF,
    pub text: String,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[derive(Default)]
pub struct ParagraphStyle {
    pub align: TextAlign,
    pub orig_font_size: f32,
    #[serde(default)]
    pub source_line_pitch: f32,
    #[serde(default)]
    pub keep_top: bool,
    #[serde(default)]
    pub is_heading: bool,
    #[serde(default)]
    pub bold_prefix: bool,
    pub fitted_font_size: f32,
    pub line_height: f32,
    pub fg_color: [u8; 4],
    pub bg_color: [u8; 4],
    #[serde(default)]
    pub scrim_color: Option<[u8; 4]>,
    #[serde(default)]
    pub font_class: FontClass,
    #[serde(default)]
    pub align_explicit_center: bool,
    #[serde(default)]
    pub is_vertical: bool,
    #[serde(default)]
    pub drop_cap_rect: Option<RectF>,
    pub needs_stroke: bool,
    pub is_truncated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CharHitBox {
    pub byte_range: std::ops::Range<usize>,
    pub rect: RectF,
    pub line_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextSelection {
    pub start_para_id: u32,
    pub start_char_idx: usize,
    pub end_para_id: u32,
    pub end_char_idx: usize,
}

pub type OcrLine = SourceLineSpan;
