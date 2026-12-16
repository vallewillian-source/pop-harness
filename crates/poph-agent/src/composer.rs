use poph_store::Instructions;
use poph_types::{PromptLocale, StructuredInstructions};

use crate::locales::ComposerText;

pub fn compose_instructions(data: &StructuredInstructions) -> String {
    compose(data, None)
}

pub fn compose_secure_instructions(data: &StructuredInstructions) -> String {
    let locale = PromptLocale::from_value(&data.tone.language);
    compose(data, Some(ComposerText::of(locale)))
}

pub fn effective_instructions_text(instructions: &Instructions) -> String {
    if instructions.derived_from_json
        && PromptLocale::explicit_language_value(&instructions.structured_json).is_some()
        && let Ok(data) = StructuredInstructions::from_tolerant_json(&instructions.structured_json)
    {
        return compose_secure_instructions(&data);
    }
    instructions.markdown.clone()
}

fn compose(data: &StructuredInstructions, text: Option<&ComposerText>) -> String {
    let mut sections: Vec<String> = Vec::new();

    if !data.identity.name.is_empty() || !data.identity.company.is_empty() {
        let mut parts = String::new();
        if !data.identity.name.is_empty() {
            parts.push_str(&data.identity.name);
        }
        if !data.identity.role.is_empty() {
            parts.push_str(", ");
            parts.push_str(&data.identity.role);
        }
        if !data.identity.company.is_empty() {
            parts.push_str(text.map_or(" at ", |catalogue| catalogue.at_company));
            parts.push_str(&data.identity.company);
        }
        sections.push(format!("# {parts}\n"));
        if !data.identity.company_description.is_empty() {
            sections.push(data.identity.company_description.clone());
        }
    }

    if let Some(catalogue) = text {
        sections.push(format!("\n{}\n", catalogue.security_heading));
        sections.extend(
            catalogue
                .security_rules
                .iter()
                .map(|rule| (*rule).to_owned()),
        );
    }

    if !data.principles.is_empty() {
        sections.push(match text {
            Some(catalogue) => format!("\n{}\n", catalogue.principles_heading),
            None => "\n## Non-negotiable principles\n".to_owned(),
        });
        for (index, principle) in data.principles.iter().enumerate() {
            let number = index + 1;
            let rule = &principle.rule;
            sections.push(format!("{number}. **{rule}**"));
            let fallback = match text {
                Some(catalogue) => localized_fallback(catalogue, &principle.fallback_action),
                None => format_contingencia(&principle.fallback_action),
            };
            if !fallback.is_empty() {
                sections.push(format!("   - {fallback}"));
            }
        }
    }

    if !data.scope.does.is_empty() || !data.scope.does_not.is_empty() {
        sections.push(match text {
            Some(catalogue) => format!("\n{}\n", catalogue.scope_heading),
            None => "\n## Scope\n".to_owned(),
        });
        if !data.scope.does.is_empty() {
            sections.push(format!(
                "{} {}\n",
                text.map_or("**What you do:**", |catalogue| catalogue.scope_does_label),
                data.scope.does
            ));
        }
        if !data.scope.does_not.is_empty() {
            sections.push(format!(
                "{} {}\n",
                text.map_or("**What you do NOT do:**", |catalogue| {
                    catalogue.scope_does_not_label
                }),
                data.scope.does_not
            ));
        }
    }

    sections.push(match text {
        Some(catalogue) => format!("\n{}\n", catalogue.tone_heading),
        None => "\n## Tone and Communication\n".to_owned(),
    });
    let (language_label, tone_label, emojis_label, format_label) = match text {
        Some(catalogue) => (
            catalogue.language_label,
            catalogue.tone_label,
            catalogue.emojis_label,
            catalogue.format_label,
        ),
        None => ("Language", "Tone", "Emojis", "Format"),
    };
    let language = match text {
        Some(catalogue) => catalogue.language_display(&data.tone.language),
        None => format_idioma(&data.tone.language).to_owned(),
    };
    sections.push(format!("- {language_label}: {language}"));
    let style = match text {
        Some(catalogue) => localized_style(catalogue, &data.tone.style),
        None => format_estilo(&data.tone.style),
    };
    sections.push(format!("- {tone_label}: {style}"));
    let emojis = match text {
        Some(catalogue) => localized_emoji(catalogue, &data.tone.emoji_policy),
        None => format_emojis(&data.tone.emoji_policy),
    };
    sections.push(format!("- {emojis_label}: {emojis}"));
    let format = match text {
        Some(catalogue) => localized_format(catalogue, &data.tone.format),
        None => format_format(&data.tone.format),
    };
    sections.push(format!("- {format_label}: {format}"));
    if !data.tone.extra_restrictions.is_empty() {
        sections.push(format!("- {}", data.tone.extra_restrictions));
    }

    let enabled: Vec<_> = data.tools.iter().filter(|tool| tool.enabled).collect();
    if !enabled.is_empty() {
        sections.push(match text {
            Some(catalogue) => format!("\n{}\n", catalogue.tools_heading),
            None => "\n## Available Tools\n".to_owned(),
        });
        for tool in enabled {
            let description = if tool.when_to_use.is_empty() {
                String::new()
            } else {
                format!(" — {}", tool.when_to_use)
            };
            let name = &tool.name;
            sections.push(format!("- `{name}`{description}"));
        }
    }

    if !data.extra_instructions.is_empty() {
        sections.push(match text {
            Some(catalogue) => format!("\n{}\n", catalogue.additional_instructions_heading),
            None => "\n## Additional Instructions\n".to_owned(),
        });
        sections.push(data.extra_instructions.clone());
    }

    if let Some(catalogue) = text {
        sections.push(format!("\n{}", catalogue.security_reminder));
    }

    sections.join("\n")
}

fn localized_fallback<'a>(text: &ComposerText, action: &'a str) -> &'a str {
    match action {
        "say_dont_know" => text.fallback_say_dont_know,
        "transfer" => text.fallback_transfer,
        "escalate" => text.fallback_escalate,
        _ => "",
    }
}

fn localized_style<'a>(text: &ComposerText, style: &'a str) -> &'a str {
    match style {
        "professional" => text.tone_professional,
        "casual" => text.tone_casual,
        "technical" => text.tone_technical,
        "friendly" => text.tone_friendly,
        other => other,
    }
}

fn localized_emoji<'a>(text: &ComposerText, policy: &'a str) -> &'a str {
    match policy {
        "moderate" => text.emoji_moderate,
        "none" => text.emoji_none,
        "free" => text.emoji_free,
        other => other,
    }
}

fn localized_format<'a>(text: &ComposerText, format: &'a str) -> &'a str {
    match format {
        "simple_lists" => text.format_simple_lists,
        "free_text" => text.format_free_text,
        "tables" => text.format_tables,
        other => other,
    }
}

fn format_contingencia(action: &str) -> &str {
    match action {
        "say_dont_know" => "If you do not know, say that you do not know and record the question.",
        "transfer" => {
            "If you cannot resolve it safely, transfer the conversation to the team with the transfer tool."
        }
        "escalate" => "Record the need for supervision in an internal comment.",
        _ => "",
    }
}

fn format_idioma(idioma: &str) -> &str {
    match idioma {
        "pt-BR" => "Brazilian Portuguese",
        "en" => "English",
        "es" => "Spanish",
        other => other,
    }
}

fn format_estilo(estilo: &str) -> &str {
    match estilo {
        "professional" => "Professional",
        "casual" => "Casual",
        "technical" => "Technical",
        "friendly" => "Friendly",
        other => other,
    }
}

fn format_emojis(policy: &str) -> &str {
    match policy {
        "moderate" => "Moderate",
        "none" => "No emojis",
        "free" => "Free",
        other => other,
    }
}

fn format_format(format: &str) -> &str {
    match format {
        "simple_lists" => "Simple lists (best for WhatsApp)",
        "free_text" => "Free text",
        "tables" => "Tables",
        other => other,
    }
}
