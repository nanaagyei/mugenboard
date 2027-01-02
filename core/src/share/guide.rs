//! How a team comes to work on one board, step by step: the same words in all three apps. The README has
//! these steps too, for people who don't have Mugen yet: change both.

use super::hub::NOT_REVIEWED;

/// The steps one person, or everyone, takes at that point.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingGuidePart {
    pub title: String,
    /// The number of its first step: they count on from part to part.
    pub first: u32,
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, uniffi::Record)]
pub struct SharingGuide {
    pub about: String,
    pub parts: Vec<SharingGuidePart>,
    /// Good to know once it works.
    pub notes: Vec<String>,
}

const PARTS: [(&str, &[&str]); 5] = [
    (
        "Everyone, before you start",
        &[
            "Make sure you have the latest version of Mugen. All of you need the same version.",
            "Install Git, from git-scm.com/downloads, if this computer doesn’t have it.",
            "Sign Git in to GitHub. The simplest way is GitHub’s own command, from cli.github.com: run “gh auth login”, \
             then “gh auth setup-git”.",
        ],
    ),
    (
        "The owner, once",
        &[
            "Make a new, empty, private repository on GitHub, for example “team-board”. Don’t use the one with your \
             code: this one only carries the board, encrypted.",
            "Open the board in Mugen and choose Share Project… in the project’s menu.",
            "Choose Git Repository, paste the address of the new repository, and click Continue.",
            "Read what will be shared, and click Share Project.",
        ],
    ),
    (
        "The owner, for each teammate",
        &[
            "On GitHub, open the new repository, then Settings › Collaborators › Add people, and add them.",
            "In Mugen, open the project’s People, click Invite Someone…, and copy the link.",
            "Send them the link. It is for one person, works once, and ends after 7 days.",
        ],
    ),
    (
        "Each teammate",
        &[
            "Accept GitHub’s invitation to the repository. It comes by email.",
            "Open the link. If nothing opens, choose Join a Shared Project… in Mugen and paste it.",
            "Enter your name and click Ask to Join. Mugen shows a code.",
            "Tell the owner the code by phone or in person, not in the chat the link came through.",
        ],
    ),
    (
        "The owner again",
        &["Open People. The teammate is listed there as asking to join. Click Let In…, compare the code with the one \
           they read to you, and let them in."],
    ),
];

#[uniffi::export]
pub fn sharing_guide() -> SharingGuide {
    let mut first = 1;
    let parts = PARTS.iter().map(|(title, steps)| {
        let part = SharingGuidePart {
            title: (*title).into(),
            first,
            steps: steps.iter().map(|step| (*step).into()).collect(),
        };
        first += steps.len() as u32;
        part
    });
    SharingGuide {
        about: "One person, the owner, has the board. Everyone else joins it.".into(),
        parts: parts.collect(),
        notes: vec![
            "The board appears on their computer soon after. From then on changes arrive by themselves, about once a \
             minute while Mugen is open."
                .into(),
            "If the board also follows a repository on GitHub, only one of you links it there for now. If two do, each \
             issue comes in twice."
                .into(),
            NOT_REVIEWED.into(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_count_on_from_part_to_part() {
        let guide = sharing_guide();
        let mut next = 1;
        for part in &guide.parts {
            assert_eq!(part.first, next, "{}", part.title);
            next += part.steps.len() as u32;
        }
        assert_eq!(next, 16);
        assert!(guide.notes.iter().any(|note| note == NOT_REVIEWED));
    }
}
