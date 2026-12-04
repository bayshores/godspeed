//! A graph scope's fact table: search_graph's ranking and the facts related to new material (the
//! facts half of the search index). Nodes are the graph's merged nodes
//! (`{ id, name, statement, aliases, .. }`); a scope is None for "No space" or a space id.

use std::sync::Arc;

use gs_core::graph::duplicates::Nearest;
use gs_json::{Json, Obj};

use crate::chunks::chunk_text;
use crate::embed::DIMS;
use crate::fusion::cosine_ranking;
use crate::index::{Search, field, hash_of, keywords_of, rank};
use crate::keyword::KeywordIndex;
use crate::table::Table;

fn aliases(node: &Json) -> Vec<&str> {
	node["aliases"].as_arr().map(|a| a.iter().map(|x| x.str_or_empty()).collect()).unwrap_or_default()
}

/// What a fact's vector is made from.
fn fact_text(node: &Json) -> String {
	format!("{}: {}", field(node, "name"), field(node, "statement"))
}

impl Search {
	/// The scope's fact table brought up to date with `nodes` (new or changed facts embedded now:
	/// facts arrive between parts of one import), with its keyword index.
	async fn current_facts(&self, scope: Option<&str>, nodes: &[Json]) -> Result<(Arc<Table>, Arc<KeywordIndex>), String> {
		let at = self.facts_file(scope);
		let writer = self.writer(&at);
		let _turn = writer.lock().await;
		let old = self.read_table_async(&at).await?;
		let hashes: Vec<String> = nodes.iter().map(|n| hash_of(&format!("{}\n{}", fact_text(n), aliases(n).join("\n")))).collect();
		let same = hashes.len() == old.rows.len() && nodes.iter().zip(&hashes).zip(&old.rows).all(|((n, h), r)| r["hash"] == Json::from(h.as_str()) && r["id"] == n["id"]);
		let table = if same {
			old
		} else {
			let texts: Vec<String> = nodes.iter().map(fact_text).collect();
			let vectors = self.with_vectors(&old, &hashes, &texts).await?;
			let rows = nodes
				.iter()
				.zip(hashes)
				.map(|(n, hash)| {
					let mut row = Obj::new();
					row.insert("id", n["id"].clone());
					row.insert("hash", hash);
					Arc::new(Json::Obj(row))
				})
				.collect();
			self.write_table_async(&at, Table::new(rows, vectors, Obj::new())).await?
		};
		let keywords = match table.keywords.get() {
			Some(ready) => ready.clone()?,
			None => {
				let (table, nodes) = (table.clone(), nodes.to_vec());
				gs_base::tasks::spawn_blocking("search", move || {
					keywords_of(&table, || {
						nodes
							.iter()
							.map(|n| {
								let words: Vec<&str> = [field(n, "name"), field(n, "statement")].into_iter().chain(aliases(n)).collect();
								(field(n, "id").to_owned(), words.join(" "))
							})
							.collect()
					})
				})
				.await
				.map_err(|e| e.to_string())??
			}
		};
		Ok((table, keywords))
	}

	/// Ids of the scope's facts (`nodes`, its graph's merged nodes) best matching a query, at most
	/// `limit`.
	pub async fn search_facts(&self, scope: Option<&str>, nodes: &[Json], query: &str, limit: usize) -> Result<Vec<String>, String> {
		if nodes.is_empty() {
			return Ok(Vec::new());
		}
		let query = [query.to_owned()];
		// Both run to the end like Promise.all's, so the table is updated even when the query fails.
		let (facts, query_vector) = tokio::join!(self.current_facts(scope, nodes), self.embed(&query, true));
		let query_vector = query_vector?;
		let (table, keywords) = facts?;
		let keyword_query = query[0].clone();
		gs_base::tasks::spawn_blocking("search", move || rank(&table, &[&query_vector], &keyword_query, &keywords, limit)).await.map_err(|e| e.to_string())
	}

	/// The existing facts most related to a passage of new material (graph building shows the
	/// extractor these). The passage is longer than the model reads, so it is cut into ~300-token
	/// windows; a fact scores its best window.
	pub async fn related_facts(&self, scope: Option<&str>, nodes: &[Json], text: &str, limit: usize) -> Result<Vec<String>, String> {
		if nodes.is_empty() {
			return Ok(Vec::new());
		}
		let owned_text = text.to_owned();
		let windows: Vec<String> = gs_base::tasks::spawn_blocking("search", move || chunk_text(&owned_text).chunks.into_iter().map(|c| c.text).collect()).await.map_err(|e| e.to_string())?;
		if windows.is_empty() {
			return Ok(Vec::new());
		}
		let (facts, vectors) = tokio::join!(self.current_facts(scope, nodes), self.embed(&windows, true));
		let vectors = vectors?;
		let (table, keywords) = facts?;
		let keyword_query = text.to_owned();
		gs_base::tasks::spawn_blocking("search", move || {
			let queries: Vec<&[f32]> = vectors.chunks(DIMS).collect();
			rank(&table, &queries, &keyword_query, &keywords, limit)
		})
		.await
		.map_err(|e| e.to_string())
	}

	/// For each new proposition (`{ name, statement, .. }`), the scope's facts nearest to it with
	/// their cosines, best first, at most `limit` (the duplicate check). The propositions are
	/// embedded like stored facts and never stored.
	pub async fn similar_facts(&self, scope: Option<&str>, nodes: &[Json], new: &[Json], limit: usize) -> Result<Vec<Nearest>, String> {
		if nodes.is_empty() || new.is_empty() {
			return Ok(vec![Vec::new(); new.len()]);
		}
		let texts: Vec<String> = new.iter().map(fact_text).collect();
		let (facts, vectors) = tokio::join!(self.current_facts(scope, nodes), self.embed(&texts, false));
		let vectors = vectors?;
		let (table, _) = facts?;
		gs_base::tasks::spawn_blocking("search", move || {
			vectors
				.chunks(DIMS)
				.map(|query| cosine_ranking(query, &table.vectors, DIMS, limit).into_iter().map(|(row, score)| (field(&table.rows[row], "id").to_owned(), score)).collect())
				.collect()
		})
		.await
		.map_err(|e| e.to_string())
	}
}
