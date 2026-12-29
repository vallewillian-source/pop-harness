use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use poph_types::{ActionActor, FieldKind};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ir {
    pub schema_version: u32,
    pub flow: Flow,
    pub trigger: Trigger,
    pub start: String,
    pub steps: Vec<Step>,
    pub decisions: Vec<Decision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    pub ends: Vec<End>,
    pub defs: Vec<Def>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trigger {
    pub when: String,
    pub not_when: Option<String>,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub name: String,
    pub instruction: Option<String>,
    pub action_actors: Vec<ActionActor>,
    pub fields: Vec<Field>,
    pub actions: Vec<Action>,
    pub on_enter: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
    pub options: Vec<String>,
    pub help: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub label: String,
    pub requires: Vec<String>,
    pub actor: Option<ActionActor>,
    pub goes_to: Destination,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub id: String,
    pub condition: Rule,
    pub then: Destination,
    pub otherwise: Destination,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct End {
    pub id: String,
    pub result: Option<String>,
    pub ends_service: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Def {
    pub name: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Component {
    SendDocument {
        id: String,
        name: String,
        document: String,
        message: Option<String>,
        values: Vec<DocumentValue>,
        goes_to: Destination,
    },
}

impl Component {
    pub fn id(&self) -> &str {
        match self {
            Self::SendDocument { id, .. } => id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::SendDocument { name, .. } => name,
        }
    }

    pub fn goes_to(&self) -> &Destination {
        match self {
            Self::SendDocument { goes_to, .. } => goes_to,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentValue {
    pub field: String,
    pub source: DocumentSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocumentSource {
    Collected { path: String },
    CollectedEquals { path: String, value: String },
    Fixed { value: String },
    FixedMark { value: bool },
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Destination {
    Step {
        id: String,
    },
    Decision {
        id: String,
    },
    Component {
        id: String,
    },
    End {
        id: String,
        result: Option<String>,
        ends_service: bool,
    },
}

impl Destination {
    pub fn id(&self) -> &str {
        match self {
            Self::Step { id }
            | Self::Decision { id }
            | Self::Component { id }
            | Self::End { id, .. } => id,
        }
    }

    pub fn is_open(&self) -> Option<&str> {
        match self {
            Self::Step { id } | Self::Decision { id } | Self::Component { id } => Some(id),
            Self::End { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Rule {
    Equal {
        field: String,
        value: String,
    },
    Different {
        field: String,
        value: String,
    },
    Greater {
        field: String,
        value: String,
    },
    Less {
        field: String,
        value: String,
    },
    Contains {
        field: String,
        value: String,
    },
    Empty {
        field: String,
    },
    AllOf {
        args: Vec<Rule>,
    },
    AnyOf {
        args: Vec<Rule>,
    },
    #[serde(rename = "not_")]
    Not {
        args: Vec<Rule>,
    },
    Function {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DocumentFieldValue {
    Text { value: String },
    Date { value: String },
    Number { value: String },
    YesNo { value: bool },
    Mark { value: bool },
    Blank,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Effect {
    MessageToCustomer {
        text: String,
    },
    #[serde(rename = "notify_whatsapp")]
    NotifyWhatsApp {
        to: String,
        message: String,
    },
    Forward {
        department: String,
    },
    SyncCalendar {
        operation: String,
        #[serde(default)]
        start: Option<String>,
        #[serde(default)]
        end: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        location: Option<String>,
        #[serde(default)]
        executor: Option<String>,
    },
    SendDocument {
        component: String,
        document: String,
        message: Option<String>,
        values: BTreeMap<String, DocumentFieldValue>,
    },
}

impl Effect {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::MessageToCustomer { .. } => "message_to_customer",
            Self::NotifyWhatsApp { .. } => "notify_whatsapp",
            Self::Forward { .. } => "forward",
            Self::SyncCalendar { .. } => "sync_calendar",
            Self::SendDocument { .. } => "send_document",
        }
    }
}

#[derive(Serialize)]
struct SendDocumentPayload<'a> {
    component: &'a str,
    document: &'a str,
    message: Option<&'a str>,
    values: &'a BTreeMap<String, DocumentFieldValue>,
}

pub fn send_document_payload_json(
    component: &str,
    document: &str,
    message: Option<&str>,
    values: &BTreeMap<String, DocumentFieldValue>,
) -> String {
    serde_json::to_string(&SendDocumentPayload {
        component,
        document,
        message,
        values,
    })
    .expect("the send_document payload is serializable")
}

impl Ir {
    pub fn flow_id(&self) -> &str {
        &self.flow.id
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("the IR is serializable by construction")
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}
