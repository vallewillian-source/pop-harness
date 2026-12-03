use poph_types::StructuredInstructions;

pub fn compose_instructions(dados: &StructuredInstructions) -> String {
    let mut sections: Vec<String> = Vec::new();

    if !dados.identity.name.is_empty() || !dados.identity.company.is_empty() {
        let mut parts = String::new();
        if !dados.identity.name.is_empty() {
            parts.push_str(&dados.identity.name);
        }
        if !dados.identity.role.is_empty() {
            parts.push_str(", ");
            parts.push_str(&dados.identity.role);
        }
        if !dados.identity.company.is_empty() {
            parts.push_str(" at ");
            parts.push_str(&dados.identity.company);
        }
        sections.push(format!("# {parts}\n"));
        if !dados.identity.company_description.is_empty() {
            sections.push(dados.identity.company_description.clone());
        }
    }

    if !dados.principles.is_empty() {
        sections.push("\n## Non-negotiable principles\n".to_owned());
        for (index, principle) in dados.principles.iter().enumerate() {
            let numero = index + 1;
            let rule = &principle.rule;
            sections.push(format!("{numero}. **{rule}**"));
            let contingencia = format_contingencia(&principle.fallback_action);
            if !contingencia.is_empty() {
                sections.push(format!("   - {contingencia}"));
            }
        }
    }

    if !dados.scope.does.is_empty() || !dados.scope.does_not.is_empty() {
        sections.push("\n## Scope\n".to_owned());
        if !dados.scope.does.is_empty() {
            sections.push(format!("**What you do:** {}\n", dados.scope.does));
        }
        if !dados.scope.does_not.is_empty() {
            sections.push(format!(
                "**What you do NOT do:** {}\n",
                dados.scope.does_not
            ));
        }
    }

    sections.push("\n## Tone and Communication\n".to_owned());
    sections.push(format!(
        "- Language: {}",
        format_idioma(&dados.tone.language)
    ));
    sections.push(format!("- Tone: {}", format_estilo(&dados.tone.style)));
    sections.push(format!(
        "- Emojis: {}",
        format_emojis(&dados.tone.emoji_policy)
    ));
    sections.push(format!("- Format: {}", format_format(&dados.tone.format)));
    if !dados.tone.extra_restrictions.is_empty() {
        sections.push(format!("- {}", dados.tone.extra_restrictions));
    }

    let enabled: Vec<_> = dados.tools.iter().filter(|tool| tool.enabled).collect();
    if !enabled.is_empty() {
        sections.push("\n## Available Tools\n".to_owned());
        for tool in enabled {
            let descricao = if tool.when_to_use.is_empty() {
                String::new()
            } else {
                format!(" — {}", tool.when_to_use)
            };
            let nome = &tool.name;
            sections.push(format!("- `{nome}`{descricao}"));
        }
    }

    if !dados.extra_instructions.is_empty() {
        sections.push("\n## Additional Instructions\n".to_owned());
        sections.push(dados.extra_instructions.clone());
    }

    sections.join("\n")
}

fn format_contingencia(acao: &str) -> &str {
    match acao {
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

fn format_format(formato: &str) -> &str {
    match formato {
        "simple_lists" => "Simple lists (best for WhatsApp)",
        "free_text" => "Free text",
        "tables" => "Tables",
        other => other,
    }
}
