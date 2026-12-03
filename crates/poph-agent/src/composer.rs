use poph_types::StructuredInstructions;

pub fn compose_instructions(data: &StructuredInstructions) -> String {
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
            parts.push_str(" at ");
            parts.push_str(&data.identity.company);
        }
        sections.push(format!("# {parts}\n"));
        if !data.identity.company_description.is_empty() {
            sections.push(data.identity.company_description.clone());
        }
    }

    if !data.principles.is_empty() {
        sections.push("\n## Non-negotiable principles\n".to_owned());
        for (index, principle) in data.principles.iter().enumerate() {
            let number = index + 1;
            let rule = &principle.rule;
            sections.push(format!("{number}. **{rule}**"));
            let contingencia = format_contingencia(&principle.fallback_action);
            if !contingencia.is_empty() {
                sections.push(format!("   - {contingencia}"));
            }
        }
    }

    if !data.scope.does.is_empty() || !data.scope.does_not.is_empty() {
        sections.push("\n## Scope\n".to_owned());
        if !data.scope.does.is_empty() {
            sections.push(format!("**What you do:** {}\n", data.scope.does));
        }
        if !data.scope.does_not.is_empty() {
            sections.push(format!(
                "**What you do NOT do:** {}\n",
                data.scope.does_not
            ));
        }
    }

    sections.push("\n## Tone and Communication\n".to_owned());
    sections.push(format!(
        "- Language: {}",
        format_idioma(&data.tone.language)
    ));
    sections.push(format!("- Tone: {}", format_estilo(&data.tone.style)));
    sections.push(format!(
        "- Emojis: {}",
        format_emojis(&data.tone.emoji_policy)
    ));
    sections.push(format!("- Format: {}", format_format(&data.tone.format)));
    if !data.tone.extra_restrictions.is_empty() {
        sections.push(format!("- {}", data.tone.extra_restrictions));
    }

    let enabled: Vec<_> = data.tools.iter().filter(|tool| tool.enabled).collect();
    if !enabled.is_empty() {
        sections.push("\n## Available Tools\n".to_owned());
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
        sections.push("\n## Additional Instructions\n".to_owned());
        sections.push(data.extra_instructions.clone());
    }

    sections.join("\n")
}

fn format_contingencia(action: &str) -> &str {
    match action {
        "say_dont_know" => "If you do not know, say that you do not know and record the question.",
        "transfer" => "Let the system decide the routing; you only welcome the customer.",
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
