use lopdf::{Dictionary, Document, Object, ObjectId};

pub(crate) const DEFAULT_MEDIA_BOX: Rect = Rect {
    x0: 0.0,
    y0: 0.0,
    x1: 612.0,
    y1: 792.0,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x0: f32,
    pub(crate) y0: f32,
    pub(crate) x1: f32,
    pub(crate) y1: f32,
}

impl Rect {
    pub(crate) fn width(self) -> f32 {
        self.x1 - self.x0
    }

    pub(crate) fn height(self) -> f32 {
        self.y1 - self.y0
    }

    fn from_points(a: f32, b: f32, c: f32, d: f32) -> Self {
        Self {
            x0: a.min(c),
            y0: b.min(d),
            x1: a.max(c),
            y1: b.max(d),
        }
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let rect = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (rect.width() > 0.0 && rect.height() > 0.0).then_some(rect)
    }

    pub(crate) fn array(self) -> Vec<Object> {
        vec![
            self.x0.into(),
            self.y0.into(),
            self.x1.into(),
            self.y1.into(),
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct VisualBox {
    pub(crate) x: f32,
    pub(crate) bottom: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PageGeometry {
    pub(crate) page_id: ObjectId,
    pub(crate) number: u32,
    pub(crate) media_box: Rect,
    pub(crate) crop_box: Rect,
    pub(crate) rotation: u16,
    pub(crate) display_width: f32,
    pub(crate) display_height: f32,
    pub(crate) matrix: [f32; 6],
}

impl PageGeometry {
    pub(crate) fn for_page(document: &Document, number: u32, page_id: ObjectId) -> Option<Self> {
        let media_box = inherited(document, page_id, b"MediaBox")
            .and_then(|object| rect_from_object(document, &object))
            .unwrap_or(DEFAULT_MEDIA_BOX);
        let crop_box = inherited(document, page_id, b"CropBox")
            .and_then(|object| rect_from_object(document, &object))
            .and_then(|crop| crop.intersect(media_box))
            .unwrap_or(media_box);
        let rotation = inherited(document, page_id, b"Rotate")
            .and_then(|object| number_from_object(document, &object))
            .map(normalize_rotation)
            .unwrap_or(0);
        let (display_width, display_height) = if rotation == 90 || rotation == 270 {
            (crop_box.height(), crop_box.width())
        } else {
            (crop_box.width(), crop_box.height())
        };
        let matrix = transform(rotation, crop_box);
        Some(Self {
            page_id,
            number,
            media_box,
            crop_box,
            rotation,
            display_width,
            display_height,
            matrix,
        })
    }

    pub(crate) fn field_box(&self, x: f32, y: f32, width: f32, height: f32) -> VisualBox {
        let box_width = width * self.display_width;
        let box_height = height * self.display_height;
        let left = x * self.display_width;
        let top = y * self.display_height;
        VisualBox {
            x: left,
            bottom: self.display_height - top - box_height,
            width: box_width,
            height: box_height,
        }
    }
}

pub(crate) fn resources(document: &Document, page_id: ObjectId) -> Dictionary {
    let mut resources = Dictionary::new();
    let mut current = page_id;
    for _ in 0..64 {
        let Ok(dictionary) = document.get_dictionary(current) else {
            break;
        };
        if let Ok(value) = dictionary.get(b"Resources")
            && let Ok((_, object)) = document.dereference(value)
            && let Ok(entry) = object.as_dict()
        {
            resources = entry.clone();
            break;
        }
        match dictionary
            .get(b"Parent")
            .ok()
            .and_then(|object| object.as_reference().ok())
        {
            Some(parent) => current = parent,
            None => break,
        }
    }
    resources
}

fn inherited(document: &Document, page_id: ObjectId, key: &[u8]) -> Option<Object> {
    let mut current = page_id;
    for _ in 0..64 {
        let dictionary = document.get_dictionary(current).ok()?;
        if let Ok(value) = dictionary.get(key) {
            return document
                .dereference(value)
                .ok()
                .map(|(_, object)| object.clone());
        }
        let parent = dictionary.get(b"Parent").ok()?;
        current = parent.as_reference().ok()?;
    }
    None
}

fn rect_from_object(document: &Document, object: &Object) -> Option<Rect> {
    let (_, value) = document.dereference(object).ok()?;
    let array = value.as_array().ok()?;
    if array.len() < 4 {
        return None;
    }
    let a = number_from_object(document, &array[0])?;
    let b = number_from_object(document, &array[1])?;
    let c = number_from_object(document, &array[2])?;
    let d = number_from_object(document, &array[3])?;
    Some(Rect::from_points(a, b, c, d))
}

fn number_from_object(document: &Document, object: &Object) -> Option<f32> {
    let (_, value) = document.dereference(object).ok()?;
    match value {
        Object::Integer(value) => Some(*value as f32),
        Object::Real(value) => Some(*value),
        _ => None,
    }
}

fn normalize_rotation(value: f32) -> u16 {
    let steps = (value / 90.0).round() as i64;
    (steps.rem_euclid(4) * 90) as u16
}

fn transform(rotation: u16, crop: Rect) -> [f32; 6] {
    match rotation {
        90 => [0.0, 1.0, -1.0, 0.0, crop.x1, crop.y0],
        180 => [-1.0, 0.0, 0.0, -1.0, crop.x1, crop.y1],
        270 => [0.0, -1.0, 1.0, 0.0, crop.x0, crop.y1],
        _ => [1.0, 0.0, 0.0, 1.0, crop.x0, crop.y0],
    }
}
