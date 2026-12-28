use std::collections::BTreeMap;

use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use serde_json::Value;

use super::font::{FONT_RESOURCE_NAME, FontEncoder, FontFace};
use super::geometry::{PageGeometry, VisualBox, resources};
use super::text::{TextLayout, layout_text};
use super::{DocumentError, DocumentReason, analyze};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldType {
    Text,
    Boolean,
}

impl FieldType {
    pub const ALL: [FieldType; 2] = [FieldType::Text, FieldType::Boolean];

    pub fn as_str(self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::Boolean => "boolean",
        }
    }

    pub fn parse(code: &str) -> Option<FieldType> {
        FieldType::ALL
            .into_iter()
            .find(|kind| kind.as_str() == code)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Text(String),
    Mark(bool),
    YesNo(bool),
    Blank,
}

impl FieldValue {
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    pub fn mark(value: bool) -> Self {
        Self::Mark(value)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FillField {
    pub key: String,
    pub field_type: FieldType,
    pub page: u32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl FillField {
    pub fn new(
        key: impl Into<String>,
        field_type: FieldType,
        page: u32,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Self {
        Self {
            key: key.into(),
            field_type,
            page,
            x,
            y,
            width,
            height,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FillRequest {
    pub fields: Vec<FillField>,
    pub values: BTreeMap<String, FieldValue>,
}

impl FillRequest {
    pub fn new(fields: Vec<FillField>, values: BTreeMap<String, FieldValue>) -> Self {
        Self { fields, values }
    }
}

enum FieldDraw {
    Text { layout: TextLayout, area: VisualBox },
    Mark(VisualBox),
}

pub fn parse_fill_request(bytes: &[u8]) -> Result<FillRequest, DocumentError> {
    let root: Value = serde_json::from_slice(bytes)
        .map_err(|error| invalid_request(format!("invalid JSON ({error})")))?;
    let object = root
        .as_object()
        .ok_or_else(|| invalid_request("the request must be an object"))?;
    let raw_fields = object
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid_request("fields must be an array"))?;
    let mut fields = Vec::with_capacity(raw_fields.len());
    let mut inline_values = Vec::new();
    for (index, raw) in raw_fields.iter().enumerate() {
        let item = raw
            .as_object()
            .ok_or_else(|| invalid_request(format!("field {index} must be an object")))?;
        let key = item
            .get("key")
            .and_then(Value::as_str)
            .filter(|key| !key.is_empty())
            .ok_or_else(|| invalid_request(format!("field {index} has no key")))?
            .to_owned();
        let field_type = item
            .get("type")
            .and_then(Value::as_str)
            .and_then(FieldType::parse)
            .ok_or_else(|| invalid_request(format!("field {key} has an invalid type")))?;
        let page = item
            .get("page")
            .and_then(Value::as_u64)
            .and_then(|page| u32::try_from(page).ok())
            .filter(|page| *page > 0)
            .ok_or_else(|| invalid_request(format!("field {key} has an invalid page")))?;
        let x = number_field(item, &key, &["x"])?;
        let y = number_field(item, &key, &["y"])?;
        let width = number_field(item, &key, &["w", "width"])?;
        let height = number_field(item, &key, &["h", "height"])?;
        fields.push(FillField {
            key: key.clone(),
            field_type,
            page,
            x,
            y,
            width,
            height,
        });
        if let Some(raw_value) = item.get("value") {
            inline_values.push((key, parse_value(raw_value)?));
        }
    }
    let mut values = BTreeMap::new();
    if let Some(raw_values) = object.get("values") {
        let map = raw_values
            .as_object()
            .ok_or_else(|| invalid_request("values must be an object"))?;
        for (key, raw) in map {
            values.insert(key.clone(), parse_value(raw)?);
        }
    }
    for (key, value) in inline_values {
        values.entry(key).or_insert(value);
    }
    Ok(FillRequest { fields, values })
}

pub fn fill_document(pdf: &[u8], request: &FillRequest) -> Result<Vec<u8>, DocumentError> {
    let loaded = analyze(pdf)?;
    let mut document = loaded.document;
    let geometries: BTreeMap<u32, PageGeometry> = loaded
        .pages
        .iter()
        .map(|page| (page.number, *page))
        .collect();
    let font = FontFace::load().map_err(|_| {
        DocumentError::new(
            DocumentReason::Damaged,
            "the embedded PDF font could not be loaded",
        )
    })?;
    let mut draws: BTreeMap<u32, Vec<FieldDraw>> = BTreeMap::new();
    let mut not_fit = Vec::new();
    for field in &request.fields {
        let geometry = geometries.get(&field.page).ok_or_else(|| {
            invalid_request(format!("field {} refers to an unknown page", field.key))
        })?;
        if !field_valid(field) {
            return Err(invalid_request(format!(
                "field {} has an invalid area",
                field.key
            )));
        }
        let area = geometry.field_box(field.x, field.y, field.width, field.height);
        let value = request
            .values
            .get(&field.key)
            .cloned()
            .unwrap_or(FieldValue::Blank);
        match field.field_type {
            FieldType::Text => {
                let Some(text) = resolve_text_value(&value)? else {
                    continue;
                };
                if text.trim().is_empty() {
                    continue;
                }
                match layout_text(&font, &text, area.width, area.height) {
                    Some(layout) if !layout.lines.is_empty() => draws
                        .entry(field.page)
                        .or_default()
                        .push(FieldDraw::Text { layout, area }),
                    Some(_) => {}
                    None => not_fit.push(field.key.clone()),
                }
            }
            FieldType::Boolean => {
                if resolve_boolean_value(&value)? {
                    draws
                        .entry(field.page)
                        .or_default()
                        .push(FieldDraw::Mark(area));
                }
            }
        }
    }
    if !not_fit.is_empty() {
        return Err(DocumentError::text_does_not_fit(not_fit));
    }
    let mut encoder = FontEncoder::new();
    for page_draws in draws.values() {
        for draw in page_draws {
            if let FieldDraw::Text { layout, .. } = draw {
                for line in &layout.lines {
                    encoder.register(&font, line);
                }
            }
        }
    }
    let font_id = if encoder.is_empty() {
        None
    } else {
        Some(encoder.add_font(&mut document, &font).map_err(|_| {
            DocumentError::new(
                DocumentReason::Damaged,
                "the embedded PDF font could not be built",
            )
        })?)
    };
    for (page_number, page_draws) in &draws {
        let geometry = geometries.get(page_number).ok_or_else(|| {
            DocumentError::new(DocumentReason::Damaged, "a page could not be updated")
        })?;
        let mut content = String::from("q\n");
        content.push_str(&matrix_line(geometry.matrix));
        content.push_str("0 g\n");
        for draw in page_draws {
            match draw {
                FieldDraw::Text { layout, area } => {
                    append_text(&mut content, &font, &encoder, layout, *area)
                }
                FieldDraw::Mark(area) => append_mark(&mut content, *area),
            }
        }
        content.push_str("Q\n");
        let mut form_resources = Dictionary::new();
        if let Some(font_id) = font_id {
            let mut fonts = Dictionary::new();
            fonts.set(FONT_RESOURCE_NAME, Object::Reference(font_id));
            form_resources.set("Font", fonts);
        }
        let form = Stream::new(
            dictionary! {
                "Type" => "XObject",
                "Subtype" => "Form",
                "BBox" => Object::Array(geometry.media_box.array()),
                "Resources" => form_resources,
            },
            content.into_bytes(),
        );
        let overlay_id = document.add_object(form);
        let mut page_resources = resources(&document, geometry.page_id);
        let mut xobjects = page_xobjects(&document, &page_resources);
        let overlay_name = unique_xobject_name(&xobjects);
        xobjects.set(overlay_name.clone(), Object::Reference(overlay_id));
        page_resources.set("XObject", xobjects);
        let original: Vec<Object> = document
            .get_page_contents(geometry.page_id)
            .into_iter()
            .map(Object::Reference)
            .collect();
        let pre = document.add_object(Stream::new(Dictionary::new(), b"q\n".to_vec()));
        let post = document.add_object(Stream::new(
            Dictionary::new(),
            format!("\nQ\nq /{overlay_name} Do\nQ\n").into_bytes(),
        ));
        let mut contents = Vec::with_capacity(original.len() + 2);
        contents.push(Object::Reference(pre));
        contents.extend(original);
        contents.push(Object::Reference(post));
        let page = document
            .get_object_mut(geometry.page_id)
            .and_then(|object| object.as_dict_mut())
            .map_err(|_| {
                DocumentError::new(DocumentReason::Damaged, "a page could not be updated")
            })?;
        page.set("Resources", page_resources);
        page.set("Contents", Object::Array(contents));
    }
    document.compress();
    let mut output = Vec::new();
    document.save_to(&mut output).map_err(|_| {
        DocumentError::new(
            DocumentReason::Damaged,
            "the filled PDF could not be written",
        )
    })?;
    Ok(output)
}

fn invalid_request(message: impl Into<String>) -> DocumentError {
    DocumentError::new(
        DocumentReason::Damaged,
        format!("invalid fill request: {}", message.into()),
    )
}

fn number_field(
    item: &serde_json::Map<String, Value>,
    key: &str,
    names: &[&str],
) -> Result<f32, DocumentError> {
    let value = names
        .iter()
        .find_map(|name| item.get(*name))
        .ok_or_else(|| invalid_request(format!("field {key} is missing a coordinate")))?;
    let number = value
        .as_f64()
        .filter(|number| number.is_finite())
        .ok_or_else(|| invalid_request(format!("field {key} has a non-numeric coordinate")))?;
    Ok(number as f32)
}

fn parse_value(raw: &Value) -> Result<FieldValue, DocumentError> {
    match raw {
        Value::Null => Ok(FieldValue::Blank),
        Value::String(text) => Ok(FieldValue::Text(text.clone())),
        Value::Bool(mark) => Ok(FieldValue::Mark(*mark)),
        Value::Number(number) => Ok(FieldValue::Text(number.to_string())),
        Value::Object(map) => {
            let kind = map
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| invalid_request("the value kind is missing"))?;
            let value = map.get("value");
            match kind {
                "text" | "date" | "number" => {
                    let text = match value {
                        Some(Value::String(text)) => text.clone(),
                        Some(Value::Number(number)) => number.to_string(),
                        Some(Value::Bool(flag)) => flag.to_string(),
                        None | Some(Value::Null) => String::new(),
                        Some(_) => return Err(invalid_request("the value is not a scalar")),
                    };
                    Ok(FieldValue::Text(text))
                }
                "yes_no" => match value {
                    Some(Value::Bool(flag)) => Ok(FieldValue::YesNo(*flag)),
                    Some(Value::Number(number)) => {
                        Ok(FieldValue::YesNo(number.as_f64().unwrap_or(0.0) != 0.0))
                    }
                    Some(Value::String(text)) => parse_bool_text(text)
                        .map(FieldValue::YesNo)
                        .ok_or_else(|| invalid_request("yes_no value is not a boolean")),
                    None | Some(Value::Null) => Ok(FieldValue::YesNo(false)),
                    Some(_) => Err(invalid_request("yes_no value is not a boolean")),
                },
                "mark" | "boolean" => match value {
                    Some(Value::Bool(flag)) => Ok(FieldValue::Mark(*flag)),
                    Some(Value::Number(number)) => {
                        Ok(FieldValue::Mark(number.as_f64().unwrap_or(0.0) != 0.0))
                    }
                    Some(Value::String(text)) => parse_bool_text(text)
                        .map(FieldValue::Mark)
                        .ok_or_else(|| invalid_request("mark value is not a boolean")),
                    None | Some(Value::Null) => Ok(FieldValue::Mark(false)),
                    Some(_) => Err(invalid_request("mark value is not a boolean")),
                },
                "blank" => Ok(FieldValue::Blank),
                _ => Err(invalid_request(format!("unknown value kind: {kind}"))),
            }
        }
        Value::Array(_) => Err(invalid_request("the value must not be an array")),
    }
}

fn parse_bool_text(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "x" | "yes" | "y" | "on" => Some(true),
        "false" | "0" | "no" | "n" | "off" | "" => Some(false),
        _ => None,
    }
}

fn resolve_text_value(value: &FieldValue) -> Result<Option<String>, DocumentError> {
    match value {
        FieldValue::Blank => Ok(None),
        FieldValue::Text(text) => Ok(Some(text.clone())),
        FieldValue::YesNo(flag) => Ok(Some(if *flag {
            "S\u{0069}m".to_owned()
        } else {
            "N\u{00e3}o".to_owned()
        })),
        FieldValue::Mark(_) => Err(invalid_request("a mark value cannot fill a text field")),
    }
}

fn resolve_boolean_value(value: &FieldValue) -> Result<bool, DocumentError> {
    match value {
        FieldValue::Blank => Ok(false),
        FieldValue::Mark(mark) | FieldValue::YesNo(mark) => Ok(*mark),
        FieldValue::Text(text) => {
            if text.trim().is_empty() {
                return Ok(false);
            }
            parse_bool_text(text)
                .ok_or_else(|| invalid_request("a text value cannot fill a boolean field"))
        }
    }
}

fn field_valid(field: &FillField) -> bool {
    let values = [field.x, field.y, field.width, field.height];
    if values.iter().any(|value| !value.is_finite()) {
        return false;
    }
    if field.width <= 0.0 || field.height <= 0.0 {
        return false;
    }
    if field.x < -0.0001 || field.y < -0.0001 {
        return false;
    }
    field.x + field.width <= 1.0001 && field.y + field.height <= 1.0001
}

fn page_xobjects(document: &Document, resources: &Dictionary) -> Dictionary {
    resources
        .get(b"XObject")
        .ok()
        .and_then(|value| document.dereference(value).ok())
        .and_then(|(_, object)| object.as_dict().ok())
        .cloned()
        .unwrap_or_default()
}

fn unique_xobject_name(xobjects: &Dictionary) -> String {
    let mut index = 0usize;
    loop {
        let candidate = if index == 0 {
            "PopOverlay".to_owned()
        } else {
            format!("PopOverlay{index}")
        };
        if !xobjects.has(candidate.as_bytes()) {
            return candidate;
        }
        index += 1;
    }
}

fn append_text(
    content: &mut String,
    font: &FontFace,
    encoder: &FontEncoder,
    layout: &TextLayout,
    area: VisualBox,
) {
    let block = layout.height();
    let top = area.bottom + area.height - (area.height - block) / 2.0;
    let x = area.x + layout.padding;
    for (index, line) in layout.lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let baseline = top - layout.ascent - index as f32 * layout.line_height;
        let hex = encoder.encode(font, line);
        if hex.is_empty() {
            continue;
        }
        content.push_str(&format!(
            "BT /{} {} Tf 1 0 0 1 {} {} Tm <{}> Tj ET\n",
            FONT_RESOURCE_NAME,
            number(layout.size),
            number(x),
            number(baseline),
            hex
        ));
    }
}

fn append_mark(content: &mut String, area: VisualBox) {
    let size = area.width.min(area.height) * 0.7;
    if size <= 0.0 {
        return;
    }
    let radius = size / 2.0;
    let center_x = area.x + area.width / 2.0;
    let center_y = area.bottom + area.height / 2.0;
    let stroke = (size * 0.12).max(0.5);
    let left = center_x - radius;
    let right = center_x + radius;
    let bottom = center_y - radius;
    let top = center_y + radius;
    content.push_str(&format!(
        "q 0 G {} w 1 J {} {} m {} {} l S {} {} m {} {} l S Q\n",
        number(stroke),
        number(left),
        number(bottom),
        number(right),
        number(top),
        number(left),
        number(top),
        number(right),
        number(bottom)
    ));
}

fn matrix_line(matrix: [f32; 6]) -> String {
    let values: Vec<String> = matrix.iter().map(|value| number(*value)).collect();
    format!("{} cm\n", values.join(" "))
}

fn number(value: f32) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let rounded = (f64::from(value) * 10000.0).round() / 10000.0;
    if rounded == 0.0 {
        return "0".to_owned();
    }
    if (rounded - rounded.round()).abs() < 0.0000001 {
        return format!("{}", rounded.round() as i64);
    }
    let formatted = format!("{rounded:.4}");
    formatted
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
