//! The learner's vault as godspeed reads it: every Markdown note under the vault folder (at most
//! `MAX_VAULT_NOTES`), kept in memory with what a search and the note writer need. A rescan
//! rereads only files whose time or size changed.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use gs_base::fsx;
use gs_base::text::{composed, same_name};
use gs_core::vault::frontmatter::{Doc, Owner};
use gs_core::vault::note_file::name_at;
use gs_core::vault::note_keys::{SPACE_KEY, STANDING_KEY};
use gs_core::vault::note_tool::WHOLE_NOTE_CHARS;
use gs_files::walk::walk_markdown;
use gs_search::vault::{VaultEntry, VaultHit, VaultIndex, VaultOwner, first_chars};

/// The most notes read; a bigger vault is read in folder order up to this many.
pub(super) const MAX_VAULT_NOTES: usize = 5_000;

/// What the reader keeps of one note.
pub(crate) struct Note {
	modified: Option<SystemTime>,
	size: u64,
	/// The file name without `.md`.
	pub name: String,
	/// The text under the frontmatter, which the search ranks on, cut where a read by path is cut. The
	/// cut keeps a big vault small in memory: at most about 100 MB of plain text at 5,000 notes.
	text: String,
	pub owner: Option<Owner>,
	/// The `class` and `confidence` keys, for godspeed's notes.
	pub space: Option<String>,
	pub standing: Option<String>,
}

pub(crate) struct VaultReader {
	root: PathBuf,
	/// The learner's home folder, whose own `Library` holds no notes.
	home: PathBuf,
	notes: HashMap<String, Arc<Note>>,
	/// The vault holds more notes than `MAX_VAULT_NOTES`.
	pub capped: bool,
	/// Built lazily on the first search for this snapshot.
	index: OnceLock<VaultIndex>,
}

fn read_note(root: &Path, rel: &str) -> io::Result<Note> {
	let file = root.join(rel);
	let meta = std::fs::metadata(&file)?;
	let doc = Doc::parse(&fsx::read_text(&file)?);
	Ok(Note { modified: meta.modified().ok(), size: meta.len(), name: name_at(rel).to_owned(), text: first_chars(doc.body.trim(), WHOLE_NOTE_CHARS), owner: doc.owner(), space: doc.scalar(SPACE_KEY), standing: doc.scalar(STANDING_KEY) })
}

fn owner_of(note: &Note) -> VaultOwner {
	match note.owner {
		Some(Owner::Topic(_)) => VaultOwner::Godspeed,
		Some(Owner::Keep) => VaultOwner::Kept,
		None => VaultOwner::Learner,
	}
}

impl VaultReader {
	/// Reads the vault at `root`; Err when the folder cannot be read.
	pub fn open(root: &Path, home: &Path) -> io::Result<VaultReader> {
		let walk = walk_markdown(root, home, MAX_VAULT_NOTES)?;
		let mut notes = HashMap::with_capacity(walk.files.len());
		for rel in walk.files {
			if let Ok(note) = read_note(root, &rel) {
				notes.insert(rel, Arc::new(note));
			}
		}
		Ok(VaultReader { root: root.to_owned(), home: home.to_owned(), notes, capped: walk.capped, index: OnceLock::new() })
	}

	pub fn root(&self) -> &Path {
		&self.root
	}

	pub fn len(&self) -> usize {
		self.notes.len()
	}

	/// Looks at the vault again without mutating this snapshot, reusing unchanged notes by `Arc`.
	/// Returns `Ok(None)` when nothing changed so the warm search index stays intact, or
	/// `Ok(Some(next))` with the updated snapshot. Err only when the vault folder itself cannot be
	/// read.
	pub fn rescan_snapshot(&self) -> io::Result<Option<VaultReader>> {
		let walk = walk_markdown(&self.root, &self.home, MAX_VAULT_NOTES)?;
		let mut changed = walk.capped != self.capped;
		let mut next: HashMap<String, Arc<Note>> = HashMap::with_capacity(walk.files.len());
		let mut reused = 0usize;
		for rel in walk.files {
			let meta = std::fs::metadata(self.root.join(&rel)).ok();
			let unchanged = match (self.notes.get(&rel), &meta) {
				(Some(old), Some(meta)) if old.size == meta.len() && old.modified == meta.modified().ok() => Some(old),
				_ => None,
			};
			if let Some(old) = unchanged {
				if next.insert(rel, Arc::clone(old)).is_none() {
					reused += 1;
				}
			} else if let Ok(note) = read_note(&self.root, &rel) {
				changed = true;
				next.insert(rel, Arc::new(note));
			}
		}
		// Any previous note not reused was removed, changed or became unreadable.
		if !changed && reused == self.notes.len() {
			return Ok(None);
		}
		Ok(Some(VaultReader { root: self.root.clone(), home: self.home.clone(), notes: next, capped: walk.capped, index: OnceLock::new() }))
	}

	/// Builds a new snapshot with `rel` reread after godspeed wrote it.
	pub fn reread_snapshot(&self, rel: &str) -> VaultReader {
		let mut notes = self.notes.clone();
		match read_note(&self.root, rel) {
			Ok(note) => {
				notes.insert(rel.to_owned(), Arc::new(note));
			}
			Err(_) => {
				notes.remove(rel);
			}
		}
		VaultReader { root: self.root.clone(), home: self.home.clone(), notes, capped: self.capped, index: OnceLock::new() }
	}

	pub fn note(&self, path: &str) -> Option<&Note> {
		self.notes.get(path).map(Arc::as_ref)
	}

	/// The path of the note whose `godspeed` key is `topic_id`. The learner may have copied it, so
	/// the `recorded` path wins while its note has the key, then the first in path order. In a vault
	/// past the limit the recorded note's file is asked (`owner_at`).
	pub fn path_of_topic<'a>(&'a self, topic_id: &str, recorded: Option<&'a str>) -> Option<&'a str> {
		let owner = Some(Owner::Topic(topic_id.to_owned()));
		recorded.filter(|path| self.owner_at(path) == owner).or_else(|| self.notes_with(|n| n.owner == owner).first().copied())
	}

	/// The note at `path` has the key of another topic than `topic_id`, so it is not that topic's.
	/// When no note was read under that name its file is asked: the vault may be past the limit, or
	/// the disk may open a note whose name has other capitals.
	pub fn is_anothers(&self, path: &str, topic_id: &str) -> bool {
		let owner = match self.note(path) {
			Some(note) => note.owner.clone(),
			None => read_note(&self.root, path).ok().and_then(|note| note.owner),
		};
		matches!(owner, Some(Owner::Topic(id)) if id != topic_id)
	}

	/// What the `godspeed` key of the note at `path` says. In a vault past the limit the note may
	/// not be among the ones read, so its file is asked.
	fn owner_at(&self, path: &str) -> Option<Owner> {
		match self.note(path) {
			Some(note) => note.owner.clone(),
			None if self.capped => read_note(&self.root, path).ok()?.owner,
			None => None,
		}
	}

	/// The first note in path order of each topic a `godspeed` key names, by topic id.
	pub fn topic_paths(&self) -> HashMap<String, String> {
		let mut out = HashMap::new();
		for path in self.notes_with(|n| matches!(n.owner, Some(Owner::Topic(_)))) {
			if let Some(Owner::Topic(id)) = self.note(path).and_then(|n| n.owner.as_ref()) {
				out.entry(id.clone()).or_insert_with(|| path.to_owned());
			}
		}
		out
	}

	/// The notes handed over with `godspeed: keep`, in path order.
	pub fn kept_paths(&self) -> Vec<&str> {
		self.notes_with(|n| n.owner == Some(Owner::Keep))
	}

	/// Up to `n` handed-over notes, as `(path, name)`: the best matches for `topic_names` first, then
	/// the others in path order.
	pub fn kept_for(&self, topic_names: &[&str], n: usize) -> Vec<(String, String)> {
		let mut places: HashMap<String, usize> = HashMap::new();
		for name in topic_names {
			for (place, hit) in self.search(name, self.len()).into_iter().filter(|hit| hit.owner == VaultOwner::Kept).enumerate() {
				let best = places.entry(hit.path).or_insert(place);
				*best = place.min(*best);
			}
		}
		let mut paths = self.kept_paths();
		paths.sort_by_key(|path| places.get(*path).copied().unwrap_or(usize::MAX));
		paths.into_iter().take(n).filter_map(|path| Some((path.to_owned(), self.note(path)?.name.clone()))).collect()
	}

	/// The notes named `name` (any case, however it keeps its accents), in path order.
	pub fn paths_named(&self, name: &str) -> Vec<&str> {
		self.notes_with(|n| same_name(&n.name, name))
	}

	/// The note names, composed and lowercase.
	pub fn names(&self) -> HashSet<String> {
		self.notes.values().map(|n| composed(&n.name).to_lowercase()).collect()
	}

	/// The file names (`name.md`), composed and lowercase, for choosing a new note's name vault-wide.
	pub fn file_names(&self) -> HashSet<String> {
		self.names().into_iter().map(|name| format!("{name}.md")).collect()
	}

	fn notes_with(&self, keep: impl Fn(&Note) -> bool) -> Vec<&str> {
		let mut paths: Vec<&str> = self.notes.iter().filter(|(_, n)| keep(n)).map(|(p, _)| p.as_str()).collect();
		paths.sort_unstable();
		paths
	}

	/// Up to `n` notes for the query, best first.
	pub fn search(&self, query: &str, n: usize) -> Vec<VaultHit> {
		let index = self.index.get_or_init(|| {
			VaultIndex::new(self.notes.iter().map(|(path, note)| VaultEntry { path: path.clone(), title: note.name.clone(), text: note.text.clone(), owner: owner_of(note) }).collect())
		});
		index.search(query, n)
	}
}

#[cfg(test)]
mod tests {
	use std::fs;

	use super::*;

	pub struct Vault(pub PathBuf);

	impl Vault {
		pub fn new() -> Vault {
			let dir = std::env::temp_dir().join(format!("gs-vault-reader-{}", gs_base::ids::uuid()));
			fs::create_dir_all(&dir).unwrap();
			Vault(dir)
		}

		pub fn write(&self, rel: &str, text: &str) {
			let file = self.0.join(rel);
			fs::create_dir_all(file.parent().unwrap()).unwrap();
			fsx::write_text_atomic(&file, text).unwrap();
		}

		pub fn reader(&self) -> VaultReader {
			VaultReader::open(&self.0, Path::new("/home")).unwrap()
		}
	}

	impl Drop for Vault {
		fn drop(&mut self) {
			let _ = fs::remove_dir_all(&self.0);
		}
	}

	#[test]
	fn notes_are_read_with_their_owner_and_found_by_search() {
		let vault = Vault::new();
		vault.write("CSE 21/Binary search.md", "---\ngodspeed: tpc_1\nclass: CSE 21\nconfidence: ok\n---\nHalve the range each step.\n");
		vault.write("Mine.md", "---\ngodspeed: keep\n---\nPigeonhole principle.\n");
		vault.write("Loose.md", "Pigeonhole again.\n");
		vault.write("notes.txt", "pigeonhole but not markdown");
		let reader = vault.reader();
		assert_eq!(reader.len(), 3);
		let note = reader.note("CSE 21/Binary search.md").unwrap();
		assert_eq!((note.space.as_deref(), note.standing.as_deref()), (Some("CSE 21"), Some("ok")));
		assert_eq!(reader.path_of_topic("tpc_1", None), Some("CSE 21/Binary search.md"));
		assert_eq!(reader.kept_paths(), ["Mine.md"]);
		assert_eq!(reader.paths_named("loose"), ["Loose.md"]);
		let hits = reader.search("pigeonhole", 10);
		assert_eq!(hits.len(), 2);
		assert!(hits.iter().any(|h| h.name == "Mine" && h.owner == VaultOwner::Kept));
	}

	#[test]
	fn the_handed_over_notes_that_match_a_topic_come_first() {
		let vault = Vault::new();
		for (name, text) in [("A", "Rice."), ("B", "Bread."), ("C", "Graph coloring."), ("D", "Binary search halves the range.")] {
			vault.write(&format!("{name}.md"), &format!("---\ngodspeed: keep\n---\n{text}\n"));
		}
		vault.write("Mine.md", "Binary search and graph coloring.\n");
		let reader = vault.reader();
		let names = |topics: &[&str], n: usize| reader.kept_for(topics, n).into_iter().map(|(_, name)| name).collect::<Vec<_>>();
		assert_eq!(names(&["Binary search", "Graph coloring"], 3), ["C", "D", "A"], "each topic's best match, then path order");
		assert_eq!(names(&["Binary search"], 2), ["D", "A"]);
		assert_eq!(names(&[], 3), ["A", "B", "C"]);
	}

	#[test]
	fn a_word_is_found_as_far_into_a_note_as_a_read_by_path_goes() {
		let vault = Vault::new();
		let filler = "word ".repeat(1_000);
		vault.write("Long.md", &format!("{filler}needle {} thimble", filler.repeat(4)));
		let reader = vault.reader();
		assert_eq!(reader.search("needle", 5).len(), 1, "past the first 5,000 characters");
		assert!(reader.search("thimble", 5).is_empty(), "past the first 20,000");
	}

	#[test]
	fn a_note_whose_file_name_has_separate_accents_is_found_by_its_name() {
		let vault = Vault::new();
		vault.write("Re\u{301}visions.md", "Chapitre 2\n");
		let reader = vault.reader();
		assert_eq!(reader.paths_named("r\u{e9}visions").len(), 1);
		assert!(reader.names().contains("r\u{e9}visions"));
	}

	#[test]
	fn a_vault_of_more_than_the_cap_is_read_up_to_the_cap() {
		let vault = Vault::new();
		for i in 0..MAX_VAULT_NOTES + 3 {
			fs::File::create(vault.0.join(format!("n{i:05}.md"))).unwrap();
		}
		let reader = vault.reader();
		assert_eq!(reader.len(), MAX_VAULT_NOTES);
		assert!(reader.capped);
	}

	#[test]
	fn a_rescan_rereads_only_what_changed() {
		let vault = Vault::new();
		vault.write("A.md", "alpha text");
		vault.write("B.md", "beta text");
		let reader = vault.reader();
		assert!(reader.rescan_snapshot().unwrap().is_none(), "nothing changed");
		// A file whose time and size are kept is not reread, so a swapped same-size body stays unseen.
		let a = vault.0.join("A.md");
		let before = fs::metadata(&a).unwrap().modified().unwrap();
		let mut file = fs::File::options().write(true).truncate(true).open(&a).unwrap();
		std::io::Write::write_all(&mut file, b"omega text").unwrap();
		file.set_modified(before).unwrap();
		assert!(reader.rescan_snapshot().unwrap().is_none());
		assert!(reader.search("omega", 5).is_empty());
		assert_eq!(reader.search("alpha", 5).len(), 1);
		// A new size is reread, a new file is added, a removed file is dropped.
		vault.write("A.md", "omega text longer now");
		vault.write("C.md", "gamma text");
		fs::remove_file(vault.0.join("B.md")).unwrap();
		let reader = reader.rescan_snapshot().unwrap().expect("changes produce a new snapshot");
		assert_eq!(reader.search("omega", 5).len(), 1);
		assert!(reader.search("alpha", 5).is_empty());
		assert!(reader.search("beta", 5).is_empty());
		assert_eq!(reader.search("gamma", 5).len(), 1);
		assert_eq!(reader.len(), 2);
	}

	#[test]
	fn a_missing_vault_is_an_error_and_a_lost_one_keeps_the_old_notes() {
		let gone = std::env::temp_dir().join(format!("gs-vault-gone-{}", gs_base::ids::uuid()));
		assert!(VaultReader::open(&gone, Path::new("/home")).is_err());
		let vault = Vault::new();
		vault.write("A.md", "alpha");
		let reader = vault.reader();
		fs::remove_dir_all(&vault.0).unwrap();
		assert!(reader.rescan_snapshot().is_err());
		assert_eq!(reader.len(), 1);
	}

	#[test]
	fn a_note_written_by_godspeed_is_seen_after_a_reread() {
		let vault = Vault::new();
		vault.write("A.md", "alpha");
		let reader = vault.reader();
		vault.write("Sub/B.md", "---\ngodspeed: tpc_9\n---\nbeta");
		let reader = reader.reread_snapshot("Sub/B.md");
		assert_eq!(reader.path_of_topic("tpc_9", None), Some("Sub/B.md"));
		assert_eq!(reader.search("beta", 5).len(), 1);
		fs::remove_file(vault.0.join("Sub/B.md")).unwrap();
		let reader = reader.reread_snapshot("Sub/B.md");
		assert_eq!(reader.path_of_topic("tpc_9", None), None);
	}
}
