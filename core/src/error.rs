use {
    crate::spec::SpecDirection,
    std::fmt::{
        Display,
        Formatter,
        Result as FmtResult,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub path: String,
}

impl Display for Error {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        let description: &'static str = match &self.kind {
            ErrorKind::UnknownStyle(_) => "style doesn't exist",
            ErrorKind::NotTransverse(_) => "converse and transverse directions do not cross",
            ErrorKind::ReservedAtomTypeId(_) => "atom type id is reserved",
            ErrorKind::DuplicateAtomTypeIds(_) => "duplicate atom type ids",
            ErrorKind::DuplicateAtomTypeIdsInGroup(_) => "group id duplicates an atom type id",
            ErrorKind::DuplicateGroupId(_) => "duplicate group ids",
            ErrorKind::TypeCircularReference(_) => "type circular reference",
            ErrorKind::GroupChildDoesntExist(_) => "group child doesn't exist",
            ErrorKind::EmptyGroup(_) => "group covers no atom types",
            ErrorKind::AtomTypeDoesntExist(_) => "specified candidate type doesn't exist",
            ErrorKind::RootBackIsKey => "the root back can't be a key/value pair",
            ErrorKind::KeyInvalidAtLocation => "key invalid at location",
            ErrorKind::KeyInvalidForGroupMember(_) => "key invalid at location",
            ErrorKind::NonKeyInvalidAtLocation(_) => "non-key invalid at location",
            ErrorKind::DuplicateBackId(_) => "duplicate back ids in atom",
            ErrorKind::BackFieldWrongType(_) => "back field is the wrong type",
            ErrorKind::ArrayMultipleAtoms => "array has multiple spliced sub-arrays",
            ErrorKind::RecordDiscardDuplicateKey(_) => "duplicate record keys",
            ErrorKind::MissingBack(_) => "missing back",
            ErrorKind::UnusedBackData(_) => "unused data from back fields",
            ErrorKind::EmptyAlignmentBase => "alignment base name is empty",
            ErrorKind::NonexistentDefaultSelection(_) => "field specified for default selection doesn't exist",
            ErrorKind::EmptyKeyBinding(_) => "key binding has no strokes",
            ErrorKind::UnknownAction(_) => "action doesn't exist",
            ErrorKind::AmbiguousKeyBinding(_) => "key binding runs two actions on one cursor",
            ErrorKind::ShadowedKeyBinding(_) => "key binding can never fire",
            ErrorKind::UnknownTextOverlay(_) => "text overlay doesn't exist",
            ErrorKind::LinkModuleNotString(_) => "a link's module field holds atoms that aren't a single string",
        };
        let values: Vec<(&'static str, String)> = match &self.kind {
            ErrorKind::UnknownStyle(e) => vec![("style", e.style.clone())],
            ErrorKind::UnknownTextOverlay(e) => vec![("overlay", e.overlay.clone())],
            ErrorKind::LinkModuleNotString(e) => vec![("atomType", e.atom_type.clone())],
            ErrorKind::NotTransverse(e) => vec![
                ("converse", format!("{:?}", e.converse)),
                ("transverse", format!("{:?}", e.transverse)),
            ],
            ErrorKind::ReservedAtomTypeId(e) => vec![("atomType", e.atom_type.clone())],
            ErrorKind::DuplicateAtomTypeIds(e) => vec![("atomType", e.atom_type.clone())],
            ErrorKind::KeyInvalidForGroupMember(e) => vec![("atomType", e.atom_type.clone())],
            ErrorKind::NonKeyInvalidAtLocation(e) => vec![("atomType", e.atom_type.clone())],
            ErrorKind::DuplicateAtomTypeIdsInGroup(e) => vec![("group", e.group.clone())],
            ErrorKind::DuplicateGroupId(e) => vec![("group", e.group.clone())],
            ErrorKind::EmptyGroup(e) => vec![("group", e.group.clone())],
            ErrorKind::TypeCircularReference(e) => vec![
                ("stack", e.stack.join(" -> ")),
                ("member", e.member.clone()),
            ],
            ErrorKind::GroupChildDoesntExist(e) => vec![("member", e.member.clone())],
            ErrorKind::AtomTypeDoesntExist(e) => vec![("candidateType", e.candidate_type.clone())],
            ErrorKind::RootBackIsKey |
            ErrorKind::KeyInvalidAtLocation |
            ErrorKind::ArrayMultipleAtoms |
            ErrorKind::EmptyAlignmentBase => vec![
            ],
            ErrorKind::DuplicateBackId(e) => vec![("id", e.id.clone())],
            ErrorKind::BackFieldWrongType(e) => vec![
                ("field", e.field.clone()),
                ("found", e.found.clone()),
                ("expected", e.expected.clone()),
            ],
            ErrorKind::RecordDiscardDuplicateKey(e) => vec![("key", e.key.clone())],
            ErrorKind::MissingBack(e) => vec![("field", e.field.clone())],
            ErrorKind::UnusedBackData(e) => vec![("unused", e.unused.clone())],
            ErrorKind::NonexistentDefaultSelection(e) => vec![("defaultSelection", e.field.clone())],
            ErrorKind::EmptyKeyBinding(e) => vec![("action", e.action.clone())],
            ErrorKind::UnknownAction(e) => vec![("action", e.action.clone()), ("known", e.known.join(", "))],
            ErrorKind::AmbiguousKeyBinding(e) => vec![
                ("binding", e.binding.clone()),
                ("action", e.action.clone()),
                ("other", e.other.clone()),
            ],
            ErrorKind::ShadowedKeyBinding(e) => vec![
                ("binding", e.binding.clone()),
                ("action", e.action.clone()),
                ("otherBinding", e.other_binding.clone()),
                ("other", e.other.clone()),
            ],
        };
        writeln!(f, "{}", description)?;
        if !self.path.is_empty() {
            writeln!(f, "* at: {}", self.path)?;
        }
        for (key, value) in values {
            writeln!(f, "* {}: {}", key, value)?;
        }
        return Ok(());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ErrorKind {
    AmbiguousKeyBinding(ErrorKindAmbiguousKeyBinding),
    ArrayMultipleAtoms,
    AtomTypeDoesntExist(ErrorKindAtomTypeDoesntExist),
    BackFieldWrongType(ErrorKindBackFieldWrongType),
    DuplicateAtomTypeIds(ErrorKindDuplicateAtomTypeIds),
    DuplicateAtomTypeIdsInGroup(ErrorKindDuplicateAtomTypeIdsInGroup),
    DuplicateBackId(ErrorKindDuplicateBackId),
    DuplicateGroupId(ErrorKindDuplicateGroupId),
    EmptyAlignmentBase,
    EmptyGroup(ErrorKindEmptyGroup),
    EmptyKeyBinding(ErrorKindEmptyKeyBinding),
    GroupChildDoesntExist(ErrorKindGroupChildDoesntExist),
    KeyInvalidAtLocation,
    KeyInvalidForGroupMember(ErrorKindKeyInvalidForGroupMember),
    LinkModuleNotString(ErrorKindLinkModuleNotString),
    MissingBack(ErrorKindMissingBack),
    NonexistentDefaultSelection(ErrorKindNonexistentDefaultSelection),
    NonKeyInvalidAtLocation(ErrorKindNonKeyInvalidAtLocation),
    NotTransverse(ErrorKindNotTransverse),
    RecordDiscardDuplicateKey(ErrorKindRecordDiscardDuplicateKey),
    ReservedAtomTypeId(ErrorKindReservedAtomTypeId),
    RootBackIsKey,
    ShadowedKeyBinding(ErrorKindShadowedKeyBinding),
    TypeCircularReference(ErrorKindTypeCircularReference),
    UnknownAction(ErrorKindUnknownAction),
    UnknownStyle(ErrorKindUnknownStyle),
    UnknownTextOverlay(ErrorKindUnknownTextOverlay),
    UnusedBackData(ErrorKindUnusedBackData),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindAmbiguousKeyBinding {
    pub action: String,
    pub binding: String,
    pub other: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindAtomTypeDoesntExist {
    pub candidate_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindBackFieldWrongType {
    pub expected: String,
    pub field: String,
    pub found: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindDuplicateAtomTypeIds {
    pub atom_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindDuplicateAtomTypeIdsInGroup {
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindDuplicateBackId {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindDuplicateGroupId {
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindEmptyGroup {
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindEmptyKeyBinding {
    pub action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindGroupChildDoesntExist {
    pub member: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindKeyInvalidForGroupMember {
    pub atom_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindLinkModuleNotString {
    pub atom_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindMissingBack {
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindNonexistentDefaultSelection {
    pub field: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindNonKeyInvalidAtLocation {
    pub atom_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindNotTransverse {
    pub converse: SpecDirection,
    pub transverse: SpecDirection,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindRecordDiscardDuplicateKey {
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindReservedAtomTypeId {
    pub atom_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindShadowedKeyBinding {
    pub action: String,
    pub binding: String,
    pub other: String,
    pub other_binding: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindTypeCircularReference {
    pub member: String,
    pub stack: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindUnknownAction {
    pub action: String,
    pub known: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindUnknownStyle {
    pub style: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindUnknownTextOverlay {
    pub overlay: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorKindUnusedBackData {
    pub unused: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MultiError(pub Vec<Error>);

impl MultiError {
    pub fn multi_error_add(&mut self, path: impl Into<String>, kind: ErrorKind) {
        self.0.push(Error {
            path: path.into(),
            kind: kind,
        });
    }

    pub fn multi_error_is_empty(&self) -> bool {
        return self.0.is_empty();
    }
}

impl Display for MultiError {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        for error in &self.0 {
            write!(f, "{}", error)?;
        }
        return Ok(());
    }
}
