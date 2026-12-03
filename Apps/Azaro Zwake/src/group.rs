// Group chats the right hand runs: what it asks for, who it hands work to, and what it reports back
use crate::team::{self, display};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub lead: String,
    /// without the lead
    pub members: Vec<String>,
    /// turns since Eng.Awni last wrote here
    pub turns: u32,
}

/// A team the right hand asked for, waiting for go
#[derive(Debug, PartialEq)]
pub struct Proposal {
    pub group: String,
    /// (name, model)
    pub members: Vec<(String, Option<String>)>,
}

/// The line "TEAM login: sara=haiku, omar=sonnet"
pub fn proposal(reply: &str) -> Option<Proposal> {
    let line = reply.lines().find_map(|l| l.trim().strip_prefix("TEAM "))?;
    let (group, list) = line.split_once(':')?;
    let group = group.trim().to_lowercase();
    let members: Vec<(String, Option<String>)> = list
        .split(',')
        .filter_map(|entry| {
            let entry = entry.trim().trim_end_matches('.');
            let (name, model) = entry.split_once('=').map_or((entry, None), |(n, m)| (n, Some(m.trim().to_lowercase())));
            let name = name.trim().trim_start_matches('@').to_lowercase();
            // the model ends up on a command line
            let model = model.filter(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') && !m.starts_with('-'));
            team::valid_name(&name).then_some((name, model))
        })
        .take(6)
        .collect();
    (team::valid_name(&group) && !members.is_empty()).then_some(Proposal { group, members })
}

/// Members named with @, in the order they appear
pub fn mentions(text: &str, members: &[String]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for (at, _) in text.match_indices('@') {
        let name: String = text[at + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect::<String>().to_lowercase();
        if members.contains(&name) && !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

/// What follows "REPORT:", the lead's word to Eng.Awni
pub fn report(reply: &str) -> Option<&str> {
    let at = reply.find("REPORT:")?;
    Some(reply[at + "REPORT:".len()..].trim())
}

/// How one member is told what is new in the group. `unseen` is already rendered
pub fn prompt(group: &Group, me: &str, unseen: &str) -> String {
    let lead = display(&group.lead);
    let part = if me == group.lead {
        let team: Vec<String> = group.members.iter().map(|m| format!("@{m}")).collect();
        format!(
            "You run this group for Eng.Awni. Your team: {}. Hand a task by writing @name and the task, check what comes back, keep them going. \
             Do not ask him unless it is really necessary. When it is all done, or you truly cannot go on without him, end with REPORT: and a short plain message for him, never in the same message as a task",
            team.join(", ")
        )
    } else {
        format!("{lead} runs this group for Eng.Awni, who approved its plan. Do what {lead} asks of you inside that plan and nothing outside it, then say what you did")
    };
    format!("This is the group chat {}. {part}.\n\n{unseen}", group.name)
}

pub fn from_json(saved: &Value) -> Vec<Group> {
    saved
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| team::valid_name(name))
        .filter_map(|(name, entry)| {
            let members = entry["members"].as_array()?.iter().filter_map(Value::as_str).filter(|m| team::valid_name(m)).map(String::from).collect();
            let lead = entry["lead"].as_str().filter(|l| team::valid_name(l))?.to_string();
            Some(Group { name: name.clone(), lead, members, turns: 0 })
        })
        .collect()
}

pub fn to_json(groups: &[Group]) -> Value {
    Value::Object(groups.iter().map(|g| (g.name.clone(), json!({"lead": g.lead, "members": g.members}))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_right_hand_asks_for() {
        let found = proposal("The plan is this\nTEAM login: sara=haiku, @Omar=sonnet, ../x, bob=--evil").unwrap();
        assert_eq!(found.group, "login");
        assert_eq!(found.members, vec![("sara".into(), Some("haiku".into())), ("omar".into(), Some("sonnet".into())), ("bob".into(), None)]);
        assert!(proposal("no team here").is_none() && proposal("TEAM ../x: sara").is_none());
        let members = vec!["sara".to_string(), "omar".to_string()];
        assert_eq!(mentions("@Omar do a, then @sara do b. @omar again, @bob no", &members), ["omar", "sara"]);
        assert_eq!(report("ok\nREPORT: all done"), Some("all done"));
        let group = Group { name: "g".into(), lead: "z".into(), members, turns: 0 };
        assert_eq!(from_json(&to_json(std::slice::from_ref(&group))), vec![group]);
    }
}
