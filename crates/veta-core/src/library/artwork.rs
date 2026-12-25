//! Covers and stills, made once for each content and kept in the cache.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use super::{Result, schema, unix_now};
use crate::extract::{Failure, Format, artwork};
use crate::item::File;
use crate::online::{Online, Size};

/// The store of pictures. Making one can take a second, so use it off the main thread.
pub struct Artwork {
    cache: Connection,
}

impl Artwork {
    pub(super) fn open(dir: Option<&Path>) -> Result<Artwork> {
        Ok(Artwork { cache: schema::open_cache(dir)? })
    }

    /// A picture that was fetched before: `Some(None)` when there's none by that path.
    pub fn fetched(&self, path: &str, size: Size) -> Result<Option<Option<Vec<u8>>>> {
        let sql = "SELECT image FROM pictures WHERE path = ? AND size = ?";
        Ok(self.cache.query_row(sql, params![path, size.code()], |r| r.get(0)).optional()?)
    }

    /// Gets a picture from its source and keeps it.
    pub fn fetch(&self, online: &Online, path: &str, size: Size) -> Result<Option<Vec<u8>>> {
        let Some(image) = online.picture(path, size)? else { return Ok(None) };
        self.cache.execute(
            "INSERT OR REPLACE INTO pictures(path, size, fetched, image) VALUES (?,?,?,?)",
            params![path, size.code(), unix_now(), image],
        )?;
        Ok(image)
    }

    /// A JPEG for the file, or `None` when it has none or can't be reached now.
    pub fn get(&self, file: &File) -> Result<Option<Vec<u8>>> {
        let known: Option<Option<Vec<u8>>> = self
            .cache
            .query_row(
                "SELECT image FROM artwork WHERE fingerprint = ? AND version = ?",
                params![file.content.0, artwork::VERSION],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(image) = known {
            return Ok(image);
        }
        let Some(format) = Format::of(&file.path).filter(|_| file.path.is_file()) else { return Ok(None) };
        let image = match artwork::read(&file.path, format) {
            Ok(image) => image,
            Err(Failure::File(_)) => None,
            // Not remembered: it may be installed later.
            Err(Failure::Tool(why)) => return Err(why.into()),
        };
        self.cache.execute(
            "INSERT OR REPLACE INTO artwork(fingerprint, version, image) VALUES (?,?,?)",
            params![file.content.0, artwork::VERSION, image],
        )?;
        Ok(image)
    }
}
