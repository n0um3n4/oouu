use std::collections::BTreeSet;
use std::io;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Source, Task, invalid};

pub(super) struct Application;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Fact {
    id: String,
    statement: String,
    skills: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Role {
    title: String,
    organization: String,
    requirements: Vec<Requirement>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    description: String,
    skill: String,
}

pub(super) struct ApplicationSources<'a> {
    facts: Vec<Fact>,
    role: Role,
    experience_file: &'a str,
    role_file: &'a str,
}

#[derive(Serialize)]
struct Match {
    requirement: String,
    fact: Fact,
}

pub(super) struct VerifiedApplication<'a> {
    title: String,
    organization: String,
    matched: Vec<Match>,
    gaps: Vec<String>,
    experience_file: &'a str,
    role_file: &'a str,
}

impl Task for Application {
    type Read<'input> = ApplicationSources<'input>;
    type Verified<'input> = VerifiedApplication<'input>;

    fn read<'a>(sources: &[Source<'a>]) -> io::Result<Self::Read<'a>> {
        let [experience, role] = sources else {
            return Err(invalid(
                "application expects experience and a role description",
            ));
        };
        let facts: Vec<Fact> = serde_json::from_str(experience.text)?;
        let mut fact_ids = BTreeSet::new();
        if facts.iter().any(|fact| {
            fact.id.trim().is_empty()
                || fact.statement.trim().is_empty()
                || !fact_ids.insert(&fact.id)
        }) {
            return Err(invalid("experience statements need unique IDs and text"));
        }
        Ok(ApplicationSources {
            facts,
            role: serde_json::from_str(role.text)?,
            experience_file: experience.name,
            role_file: role.name,
        })
    }

    fn verify(input: Self::Read<'_>) -> io::Result<Self::Verified<'_>> {
        let mut matched = Vec::new();
        let mut gaps = Vec::new();
        for requirement in input.role.requirements {
            if let Some(fact) = input
                .facts
                .iter()
                .find(|fact| fact.skills.contains(&requirement.skill))
            {
                matched.push(Match {
                    requirement: requirement.description,
                    fact: fact.clone(),
                });
            } else {
                gaps.push(requirement.description);
            }
        }
        Ok(VerifiedApplication {
            title: input.role.title,
            organization: input.role.organization,
            matched,
            gaps,
            experience_file: input.experience_file,
            role_file: input.role_file,
        })
    }

    fn present(checked: Self::Verified<'_>) -> Value {
        let mut draft = format!(
            "Dear {} team,\n\nI would like to apply for the {} role.\n",
            checked.organization, checked.title,
        );
        let mut used = BTreeSet::new();
        for link in &checked.matched {
            if used.insert(&link.fact.id) {
                draft.push('\n');
                draft.push_str(&link.fact.statement);
            }
        }
        draft.push_str("\n\nThank you for considering my application.\n");
        json!({
            "role": checked.title,
            "draft": draft,
            "matched": checked.matched,
            "requirements_to_review": checked.gaps,
            "experience_source": checked.experience_file,
            "requirements_source": checked.role_file,
        })
    }
}
