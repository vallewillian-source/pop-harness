use poph_types::{
    AddressBookName, CONTACT_ABOUT_MAX_CHARS, CONTACT_DESCRIPTION_MAX_CHARS,
    CONTACT_DETAILS_MAX_BYTES, CONTACT_MAX_WEBSITES, CONTACT_NAME_MAX_CHARS, ContactObservation,
    ObservationSource, clean_contact_text,
};
use serde_json::{Map, Value};

use crate::error::EvolutionError;

pub const CONTACTS_UPSERT_EVENT: &str = "contacts.upsert";
pub const CONTACTS_UPDATE_EVENT: &str = "contacts.update";

const WEBSITE_MAX_CHARS: usize = 500;
const EMAIL_MAX_CHARS: usize = 254;
const CATEGORY_MAX_CHARS: usize = 200;
const ADDRESS_MAX_CHARS: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberStatus {
    pub exists: bool,
    pub phone: Option<String>,
    pub jid: Option<String>,
    pub lid: Option<String>,
}

impl NumberStatus {
    pub fn external_key(&self, fallback_digits: &str) -> String {
        if let Some(phone) = self
            .phone
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return phone.to_owned();
        }
        if let Some(lid) = self.lid.as_deref().and_then(normalize_lid) {
            return lid;
        }
        if let Some(jid) = self
            .jid
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            && let Some((phone, lid)) = parse_number_jid(jid)
        {
            if let Some(phone) = phone {
                return phone;
            }
            if let Some(lid) = lid {
                return lid;
            }
        }
        fallback_digits.to_owned()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProfileData {
    pub status: Value,
    pub business: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Peer {
    external_key: String,
    phone: Option<String>,
    alias: Option<String>,
}

pub fn parse_contacts_event(
    body: &Value,
    line_phone: Option<&str>,
    observed_at: i64,
) -> Vec<ContactObservation> {
    let event = text_field(body, "event").unwrap_or_default();
    if !event.eq_ignore_ascii_case(CONTACTS_UPSERT_EVENT) {
        return Vec::new();
    }
    let data = body.get("data").unwrap_or(&Value::Null);
    let Some(items) = data.as_array() else {
        return Vec::new();
    };
    let own = line_digits(line_phone);
    let mut observations = Vec::new();
    for item in items {
        if let Some(observation) = upsert_item(item, own.as_deref(), line_phone, observed_at) {
            observations.push(observation);
        }
    }
    observations
}

pub fn parse_contacts_snapshot(
    body: &Value,
    line_phone: Option<&str>,
    observed_at: i64,
) -> Vec<ContactObservation> {
    let items = snapshot_items(body);
    let own = line_digits(line_phone);
    let mut observations = Vec::new();
    for item in items {
        if let Some(observation) = snapshot_item(&item, own.as_deref(), line_phone, observed_at) {
            observations.push(observation);
        }
    }
    observations
}

pub fn parse_number_status(body: &Value) -> Result<NumberStatus, EvolutionError> {
    let items = body
        .as_array()
        .ok_or_else(|| invalid_number_check("the response is not a list"))?;
    let entry = match items.as_slice() {
        [entry] if entry.is_object() => entry,
        _ => return Err(invalid_number_check("the response has no single result")),
    };
    let exists = entry
        .get("exists")
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid_number_check("the result has no boolean exists"))?;
    if !exists {
        return Ok(NumberStatus {
            exists: false,
            phone: None,
            jid: None,
            lid: None,
        });
    }
    let jid =
        text_field(entry, "jid").ok_or_else(|| invalid_number_check("the result has no jid"))?;
    let (phone, jid_lid) = parse_number_jid(&jid)
        .ok_or_else(|| invalid_number_check("the result has an invalid jid"))?;
    let lid = text_field(entry, "lid")
        .filter(|value| value.ends_with("@lid"))
        .and_then(|value| normalize_lid(&value))
        .or(jid_lid);
    Ok(NumberStatus {
        exists: true,
        phone,
        jid: Some(jid),
        lid,
    })
}

pub fn profile_from_fetch_response(body: &Value) -> Result<ProfileData, EvolutionError> {
    let root = body
        .as_object()
        .ok_or_else(|| invalid_profile_response("the response is not an object"))?;
    let wuid = root
        .get("wuid")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| invalid_profile_response("the response has no wuid"))?;
    if wuid.ends_with("@g.us") {
        return Err(invalid_profile_response("the response names a group"));
    }
    if root
        .get("numberExists")
        .is_some_and(|value| value.as_bool() != Some(true))
    {
        return Err(invalid_profile_response(
            "the response does not confirm the number",
        ));
    }
    let status = text_field(body, "status")
        .map(|value| serde_json::json!({"status": value}))
        .unwrap_or_else(|| serde_json::json!({}));
    let mut business = Map::new();
    if let Some(name) = text_field(body, "name") {
        business.insert("name".to_owned(), Value::String(name));
    }
    if let Some(email) = text_field(body, "email") {
        business.insert("email".to_owned(), Value::String(email));
    }
    if let Some(description) = text_field(body, "description") {
        business.insert("description".to_owned(), Value::String(description));
    }
    if let Some(website) = text_field(body, "website") {
        business.insert("website".to_owned(), Value::String(website));
    }
    Ok(ProfileData {
        status,
        business: Value::Object(business),
    })
}

pub fn profile_observation(
    jid: &str,
    alt_jid: Option<&str>,
    profile: &ProfileData,
    line_phone: Option<&str>,
    observed_at: i64,
) -> Option<ContactObservation> {
    let peer = peer_from_jids(jid, alt_jid)?;
    if is_own(&peer, line_digits(line_phone).as_deref()) {
        return None;
    }
    let about = about_text(&profile.status);
    let business_name = text_field(&profile.business, "businessName")
        .or_else(|| text_field(&profile.business, "name"))
        .and_then(|value| clean_contact_text(&value, CONTACT_NAME_MAX_CHARS));
    let details = build_details(about.as_deref(), &profile.business);
    Some(ContactObservation {
        external_key: peer.external_key,
        phone: peer.phone,
        alias: peer.alias,
        address_book_name: AddressBookName::Keep,
        business_name,
        profile_name: None,
        details,
        source: ObservationSource::Profile,
        line_phone: owned_line_phone(line_phone),
        observed_at,
    })
}

pub fn build_details(about: Option<&str>, business: &Value) -> Option<Value> {
    let about = about.and_then(|value| clean_contact_text(value, CONTACT_ABOUT_MAX_CHARS));
    let mut business_object = Map::new();
    if let Some(email) =
        text_field(business, "email").and_then(|value| clean_contact_text(&value, EMAIL_MAX_CHARS))
    {
        business_object.insert("email".to_owned(), Value::String(email));
    }
    let websites = websites_in(business);
    if !websites.is_empty() {
        business_object.insert(
            "website".to_owned(),
            Value::Array(websites.into_iter().map(Value::String).collect()),
        );
    }
    if let Some(description) = text_field(business, "description")
        .and_then(|value| clean_contact_text(&value, CONTACT_DESCRIPTION_MAX_CHARS))
    {
        business_object.insert("description".to_owned(), Value::String(description));
    }
    if let Some(category) = text_field(business, "category")
        .and_then(|value| clean_contact_text(&value, CATEGORY_MAX_CHARS))
    {
        business_object.insert("category".to_owned(), Value::String(category));
    }
    if let Some(address) = address_text(business) {
        business_object.insert("address".to_owned(), Value::String(address));
    }
    if about.is_none() && business_object.is_empty() {
        return None;
    }
    let mut root = Map::new();
    root.insert("version".to_owned(), Value::from(1));
    if let Some(about) = about {
        root.insert("about".to_owned(), Value::String(about));
    }
    if !business_object.is_empty() {
        root.insert("business".to_owned(), Value::Object(business_object));
    }
    let details = Value::Object(root);
    Some(fit_details(details))
}

fn upsert_item(
    item: &Value,
    own_digits: Option<&str>,
    line_phone: Option<&str>,
    observed_at: i64,
) -> Option<ContactObservation> {
    if !item.is_object() {
        return None;
    }
    let jid = text_field(item, "id").or_else(|| text_field(item, "remoteJid"))?;
    let alt = text_field(item, "lid")
        .or_else(|| text_field(item, "remoteJidAlt"))
        .or_else(|| text_field(item, "lidJid"));
    let peer = peer_from_jids(&jid, alt.as_deref())?;
    if is_own(&peer, own_digits) {
        return None;
    }
    let profile_name = text_field(item, "notify")
        .or_else(|| text_field(item, "pushName"))
        .and_then(|value| clean_contact_text(&value, CONTACT_NAME_MAX_CHARS));
    let address_book_name = match text_field(item, "name") {
        Some(name) => {
            let cleaned = clean_contact_text(&name, CONTACT_NAME_MAX_CHARS);
            match cleaned {
                Some(value) if !is_number_named(&value, &peer) => AddressBookName::Set(value),
                Some(_) => AddressBookName::Clear,
                None => AddressBookName::Keep,
            }
        }
        None => AddressBookName::Keep,
    };
    Some(ContactObservation {
        external_key: peer.external_key,
        phone: peer.phone,
        alias: peer.alias,
        address_book_name,
        business_name: None,
        profile_name,
        details: None,
        source: ObservationSource::AddressBookEvent,
        line_phone: owned_line_phone(line_phone),
        observed_at,
    })
}

fn snapshot_item(
    item: &Value,
    own_digits: Option<&str>,
    line_phone: Option<&str>,
    observed_at: i64,
) -> Option<ContactObservation> {
    if !item.is_object() {
        return None;
    }
    let jid = text_field(item, "remoteJid")
        .or_else(|| text_field(item, "id"))
        .or_else(|| text_field(item, "jid"))?;
    let alt = text_field(item, "lid").or_else(|| text_field(item, "remoteJidAlt"));
    let peer = peer_from_jids(&jid, alt.as_deref())?;
    if is_own(&peer, own_digits) {
        return None;
    }
    let profile_name = text_field(item, "pushName")
        .or_else(|| text_field(item, "name"))
        .and_then(|value| clean_contact_text(&value, CONTACT_NAME_MAX_CHARS));
    Some(ContactObservation {
        external_key: peer.external_key,
        phone: peer.phone,
        alias: peer.alias,
        address_book_name: AddressBookName::Keep,
        business_name: None,
        profile_name,
        details: None,
        source: ObservationSource::Snapshot,
        line_phone: owned_line_phone(line_phone),
        observed_at,
    })
}

fn snapshot_items(body: &Value) -> Vec<Value> {
    if let Some(items) = body.as_array() {
        return items.clone();
    }
    if let Some(records) = body.get("records").and_then(Value::as_array) {
        return records.clone();
    }
    if let Some(contacts) = body.get("contacts").and_then(Value::as_array) {
        return contacts.clone();
    }
    Vec::new()
}

fn peer_from_jids(primary: &str, alt: Option<&str>) -> Option<Peer> {
    let primary = primary.trim();
    if primary.is_empty() || is_filtered_jid(primary) {
        return None;
    }
    if let Some(alt) = alt.map(str::trim).filter(|value| !value.is_empty())
        && is_filtered_jid(alt)
    {
        return None;
    }
    let mut phone: Option<String> = None;
    let mut lid: Option<String> = None;
    for candidate in std::iter::once(primary).chain(alt.map(str::trim).filter(|v| !v.is_empty())) {
        if candidate.ends_with("@lid") {
            if lid.is_none() {
                lid = normalize_lid(candidate);
            }
        } else if phone.is_none() {
            let digits = jid_digits(candidate);
            if !digits.is_empty() {
                phone = Some(digits);
            }
        }
    }
    if let Some(phone) = phone {
        return Some(Peer {
            external_key: phone.clone(),
            phone: Some(phone),
            alias: lid,
        });
    }
    let lid = lid?;
    Some(Peer {
        external_key: lid.clone(),
        phone: None,
        alias: Some(lid),
    })
}

fn is_filtered_jid(jid: &str) -> bool {
    jid == "status@broadcast"
        || jid.ends_with("@g.us")
        || jid.ends_with("@broadcast")
        || jid.ends_with("@newsletter")
}

fn is_own(peer: &Peer, own_digits: Option<&str>) -> bool {
    let Some(own) = own_digits else {
        return false;
    };
    peer.phone.as_deref() == Some(own) || peer.external_key == own
}

fn is_number_named(name: &str, peer: &Peer) -> bool {
    let name_digits = digits_only(name);
    let only_digits = !name_digits.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_digit() || character == '+' || character.is_whitespace()
        });
    if !only_digits {
        return false;
    }
    if let Some(phone) = peer.phone.as_deref() {
        return name_digits == phone;
    }
    if let Some(alias) = peer.alias.as_deref() {
        return name_digits == jid_digits(alias);
    }
    false
}

fn line_digits(line_phone: Option<&str>) -> Option<String> {
    let digits = digits_only(line_phone.unwrap_or_default());
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

fn owned_line_phone(line_phone: Option<&str>) -> Option<String> {
    line_digits(line_phone)
}

fn digits_only(value: &str) -> String {
    value.chars().filter(char::is_ascii_digit).collect()
}

fn jid_digits(jid: &str) -> String {
    let local = jid.split('@').next().unwrap_or_default();
    let local = local.split(':').next().unwrap_or_default();
    digits_only(local)
}

fn normalize_lid(jid: &str) -> Option<String> {
    let local = jid.strip_suffix("@lid")?;
    let local = local.split(':').next().unwrap_or_default();
    if local.is_empty() || !local.bytes().all(|byte| byte.is_ascii_digit()) {
        None
    } else {
        Some(format!("{local}@lid"))
    }
}

fn parse_number_jid(jid: &str) -> Option<(Option<String>, Option<String>)> {
    let (local, server) = jid.split_once('@')?;
    if local.is_empty() || server.contains('@') {
        return None;
    }
    let local = local.split(':').next().unwrap_or_default();
    let digits = local.strip_prefix('+').unwrap_or(local);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    match server {
        "s.whatsapp.net" | "c.us" => Some((Some(digits.to_owned()), None)),
        "lid" => Some((None, Some(format!("{digits}@lid")))),
        _ => None,
    }
}

fn invalid_number_check(reason: &str) -> EvolutionError {
    EvolutionError::InvalidResponse(format!("unexpected number check response: {reason}"))
}

fn invalid_profile_response(reason: &str) -> EvolutionError {
    EvolutionError::InvalidResponse(format!("unexpected profile response: {reason}"))
}

fn text_field(value: &Value, field: &str) -> Option<String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|text| !text.trim().is_empty())
}

fn about_text(status_body: &Value) -> Option<String> {
    let status = status_body.get("status").unwrap_or(status_body);
    match status {
        Value::String(text) => clean_contact_text(text, CONTACT_ABOUT_MAX_CHARS),
        Value::Object(_) => text_field(status, "status")
            .and_then(|text| clean_contact_text(&text, CONTACT_ABOUT_MAX_CHARS)),
        _ => None,
    }
}

fn websites_in(business: &Value) -> Vec<String> {
    let mut websites = Vec::new();
    for field in ["websites", "website"] {
        match business.get(field) {
            Some(Value::Array(items)) => {
                for item in items {
                    if let Some(text) = item.as_str()
                        && let Some(cleaned) = clean_contact_text(text, WEBSITE_MAX_CHARS)
                    {
                        websites.push(cleaned);
                    }
                }
            }
            Some(Value::String(text)) => {
                if let Some(cleaned) = clean_contact_text(text, WEBSITE_MAX_CHARS) {
                    websites.push(cleaned);
                }
            }
            _ => {}
        }
        if !websites.is_empty() {
            break;
        }
    }
    websites.truncate(CONTACT_MAX_WEBSITES);
    websites
}

fn address_text(business: &Value) -> Option<String> {
    match business.get("address") {
        Some(Value::String(text)) => clean_contact_text(text, ADDRESS_MAX_CHARS),
        Some(Value::Object(fields)) => {
            let parts: Vec<String> = fields
                .values()
                .filter_map(Value::as_str)
                .filter_map(|text| clean_contact_text(text, ADDRESS_MAX_CHARS))
                .collect();
            if parts.is_empty() {
                None
            } else {
                clean_contact_text(&parts.join(", "), ADDRESS_MAX_CHARS)
            }
        }
        _ => None,
    }
}

fn fit_details(mut details: Value) -> Value {
    while serde_json::to_vec(&details)
        .map(|bytes| bytes.len())
        .unwrap_or(0)
        > CONTACT_DETAILS_MAX_BYTES
    {
        if shrink_field(&mut details, &["business", "description"]) {
            continue;
        }
        if shrink_field(&mut details, &["about"]) {
            continue;
        }
        if let Some(object) = details.as_object_mut() {
            object.remove("business");
            continue;
        }
        break;
    }
    details
}

fn shrink_field(details: &mut Value, path: &[&str]) -> bool {
    let mut current = details;
    for key in path {
        let Some(next) = current
            .as_object_mut()
            .and_then(|object| object.get_mut(*key))
        else {
            return false;
        };
        current = next;
    }
    let Some(text) = current.as_str() else {
        return false;
    };
    if text.chars().count() <= 1 {
        return false;
    }
    let cut = text.chars().count().div_ceil(2);
    *current = Value::String(text.chars().take(cut).collect());
    true
}
