use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ChangedFile {
    pub path: String,
    pub kind: String,
    #[serde(default)]
    pub added: Option<u32>,
    #[serde(default)]
    pub removed: Option<u32>,
    #[serde(default)]
    pub by_pi: bool,
    /// Changes whenever the file does (its size and modification time); absent for a deleted file.
    #[serde(default)]
    pub version: Option<String>,
}

/// A file Pi wrote or edited that git shows no uncommitted change for (committed since, or no repository).
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PiEditedFile {
    pub path: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub entry_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RepoMeta {
    #[serde(default)]
    pub root: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub head: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ChangesResponse {
    #[serde(default)]
    pub repo: Option<RepoMeta>,
    #[serde(default)]
    pub files: Vec<ChangedFile>,
    #[serde(default)]
    pub more: u32,
    /// Files Pi wrote or edited that git shows no change for, with Pi's last call entry id.
    #[serde(default)]
    pub pi_only: Vec<PiEditedFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesListResponse {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub same: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    #[serde(default)]
    pub dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileViewResponse {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub display: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub truncated: Option<bool>,
    #[serde(default)]
    pub entries: Option<Vec<FolderEntry>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBranch {
    pub name: String,
    #[serde(default)]
    pub current: bool,
    #[serde(default)]
    pub subject: Option<String>,
    // ── area: protocol ──
    /// When its last commit was made (milliseconds); none for a branch with no commits.
    #[serde(default, deserialize_with = "de_opt_u64_lenient")]
    pub at: Option<u64>,
    /// The remote branch it follows.
    #[serde(default)]
    pub upstream: Option<BranchUpstream>,
    /// The folder of another worktree that has it checked out: git switches to it only there.
    #[serde(default)]
    pub worktree: Option<String>,
}

/// The remote branch a local branch follows: how far ahead and behind, or `gone` when it was deleted.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BranchUpstream {
    pub name: String,
    #[serde(default)]
    pub ahead: u32,
    #[serde(default)]
    pub behind: u32,
    #[serde(default)]
    pub gone: bool,
}

/// A remote branch with no local branch of its name: switching to it (`track`) makes one that follows it.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBranch {
    pub name: String,
    #[serde(default, deserialize_with = "de_u64_lenient")]
    pub at: u64,
    #[serde(default)]
    pub subject: String,
}

/// What a folder has checked out: a branch, or a commit with no branch.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BranchHead {
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub detached: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BranchesResponse {
    #[serde(default)]
    pub local: Vec<LocalBranch>,
    /// How many files have uncommitted changes (they go along to the branch switched to). Older servers
    /// sent a flag (read as 0 or 1).
    #[serde(default, deserialize_with = "de_count_lenient")]
    pub changed: u32,
    // ── area: protocol ──
    #[serde(default)]
    pub head: Option<BranchHead>,
    /// Remote branches with no local branch of their name, newest first.
    #[serde(default)]
    pub remote: Vec<RemoteBranch>,
    /// Branches left out of the lists, past the most each shows.
    #[serde(default)]
    pub more: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsDir {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FsBrowseResponse {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub dirs: Vec<FsDir>,
    #[serde(default)]
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptTemplate {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub argument_hint: Option<String>,
    #[serde(default)]
    pub skill: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubmitResponse {
    pub submission_id: u64,
    pub request_id: String,
}
