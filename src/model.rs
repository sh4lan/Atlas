use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// World-space point shown at the centre of the canvas viewport.
    pub center: [f32; 2],
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            zoom: 1.0,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Checkpoint {
    pub id: u64,
    pub name: String,
    pub camera: Camera,
    /// Previous names, used to resolve old links without rewriting.
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Block {
    Text {
        id: u64,
        pos: [f32; 2],
        size: [f32; 2],
        text: String,
    },
    Image {
        id: u64,
        pos: [f32; 2],
        size: [f32; 2],
        asset: String,
    },
}

impl Block {
    pub fn id(&self) -> u64 {
        match self {
            Block::Text { id, .. } | Block::Image { id, .. } => *id,
        }
    }

    pub fn pos(&self) -> [f32; 2] {
        match self {
            Block::Text { pos, .. } | Block::Image { pos, .. } => *pos,
        }
    }

    pub fn pos_mut(&mut self) -> &mut [f32; 2] {
        match self {
            Block::Text { pos, .. } | Block::Image { pos, .. } => pos,
        }
    }

    pub fn size(&self) -> [f32; 2] {
        match self {
            Block::Text { size, .. } | Block::Image { size, .. } => *size,
        }
    }

    pub fn size_mut(&mut self) -> &mut [f32; 2] {
        match self {
            Block::Text { size, .. } | Block::Image { size, .. } => size,
        }
    }

    pub fn is_text(&self) -> bool {
        matches!(self, Block::Text { .. })
    }

    /// Content equality ignoring cached text-block height (which is re-measured every frame).
    pub fn same_content(&self, other: &Block) -> bool {
        match (self, other) {
            (
                Block::Text {
                    id: a,
                    pos: ap,
                    text: at,
                    ..
                },
                Block::Text {
                    id: b,
                    pos: bp,
                    text: bt,
                    ..
                },
            ) => a == b && ap == bp && at == bt,
            (
                Block::Image {
                    id: a,
                    pos: ap,
                    size: asz,
                    asset: aa,
                },
                Block::Image {
                    id: b,
                    pos: bp,
                    size: bsz,
                    asset: ba,
                },
            ) => a == b && ap == bp && asz == bsz && aa == ba,
            _ => false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Canvas {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub camera: Camera,
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default)]
    pub checkpoints: Vec<Checkpoint>,
    #[serde(default)]
    pub next_id: u64,
    /// When set, clicking/dragging/resizing blocks does not change their z-order.
    #[serde(default)]
    pub z_locked: bool,
}

fn default_version() -> u32 {
    1
}

impl Canvas {
    pub fn alloc_id(&mut self) -> u64 {
        if self.next_id < 1 {
            self.next_id = 1;
        }
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Equality of everything that should be undoable (ignores the current camera).
    pub fn content_eq(&self, other: &Canvas) -> bool {
        self.checkpoints == other.checkpoints
            && self.blocks.len() == other.blocks.len()
            && self
                .blocks
                .iter()
                .zip(&other.blocks)
                .all(|(a, b)| a.same_content(b))
    }
}

impl Canvas {
    pub fn empty() -> Self {
        Self {
            version: 1,
            camera: Camera::default(),
            blocks: Vec::new(),
            checkpoints: Vec::new(),
            next_id: 1,
            z_locked: false,
        }
    }
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            version: 1,
            camera: Camera::default(),
            blocks: vec![Block::Text {
                id: 1,
                pos: [-300.0, -190.0],
                size: [420.0, 0.0],
                text: "# Welcome to Atlas\n\nA canvas for **notes** and **images**.\n\n- Double-click empty canvas to add a text block\n- Paste (`Ctrl+V`) or drop images onto the canvas\n- Click an image to select it, drag its edges to resize\n- Scroll to zoom, drag empty canvas to pan\n- Save camera views as **checkpoints** in the sidebar\n\n> Your canvas is saved automatically."
                    .to_owned(),
            }],
            checkpoints: Vec::new(),
            next_id: 2,
            z_locked: false,
        }
    }
}

/// One canvas in `project.json`. `dir` is stable and never changes on rename.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CanvasEntry {
    pub id: u64,
    pub name: String,
    pub dir: String,
    /// Previous names, used to resolve old links without rewriting.
    #[serde(default)]
    pub aliases: Vec<String>,
}

fn default_active() -> u64 {
    1
}

fn default_next_canvas_id() -> u64 {
    2
}

pub fn default_accent() -> [u8; 3] {
    crate::theme::DEFAULT_ACCENT
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Project {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default)]
    pub canvases: Vec<CanvasEntry>,
    #[serde(default = "default_active")]
    pub active: u64,
    #[serde(default = "default_next_canvas_id")]
    pub next_canvas_id: u64,
    /// UI accent color, RGB. Defaults to red.
    #[serde(default = "default_accent")]
    pub accent: [u8; 3],
}

impl Project {
    pub fn entry(&self, id: u64) -> Option<&CanvasEntry> {
        self.canvases.iter().find(|c| c.id == id)
    }

    pub fn active_entry(&self) -> Option<&CanvasEntry> {
        self.entry(self.active)
    }
}
