// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::{KnotEffectAuthority, KnotEffectFetcher, KnotEffectPolicy};

/// Admit the same guarded effect providers for a native embedded or child endpoint.
pub fn rooted_effect_authority(
    policy: KnotEffectPolicy,
    file_root: Option<&Path>,
    max_bytes: usize,
) -> Result<KnotEffectAuthority, String> {
    if policy
        .allowed_schemes
        .iter()
        .any(|scheme| scheme == "titan")
    {
        return Err(
            "Titan is an upload protocol and cannot be admitted as a Knot read effect".into(),
        );
    }
    let allow_file = policy.allowed_schemes.iter().any(|scheme| scheme == "file");
    let allow_network = policy
        .allowed_schemes
        .iter()
        .any(|scheme| is_read_network_scheme(scheme));
    let allow_lua = policy
        .allowed_languages
        .iter()
        .any(|language| language == "lua");
    let file = allow_file
        .then(|| {
            let root = file_root.ok_or("File includes require a directory-root endpoint")?;
            RootedFileFetcher::new(root, max_bytes)
        })
        .transpose()?;
    #[cfg(feature = "peers")]
    let network = allow_network
        .then(|| NetworkEffectFetcher::new(max_bytes))
        .transpose()?;
    #[cfg(not(feature = "peers"))]
    if allow_network {
        return Err("This Knot build has no network include provider".into());
    }
    let mut authority = KnotEffectAuthority::new(policy);
    if allow_file || allow_network {
        authority = authority.with_fetcher(RoutedEffectFetcher {
            file,
            #[cfg(feature = "peers")]
            network,
        });
    }
    if allow_lua {
        authority = authority.register_evaluator(script_didge::LuaEvaluator::new());
    }
    Ok(authority)
}

pub fn is_read_network_scheme(scheme: &str) -> bool {
    matches!(
        scheme,
        "http" | "https" | "gemini" | "gopher" | "finger" | "spartan" | "nex" | "guppy"
    )
}

pub struct RoutedEffectFetcher {
    pub file: Option<RootedFileFetcher>,
    #[cfg(feature = "peers")]
    pub network: Option<NetworkEffectFetcher>,
}

impl KnotEffectFetcher for RoutedEffectFetcher {
    fn fetch(&mut self, address: &str) -> Result<inker::Fetched, String> {
        let scheme = url::Url::parse(address)
            .map_err(|error| format!("could not parse effect address {address}: {error}"))?
            .scheme()
            .to_ascii_lowercase();
        match scheme.as_str() {
            "file" => self
                .file
                .as_mut()
                .ok_or_else(|| "Knot has no file effect provider".to_string())?
                .fetch(address),
            #[cfg(feature = "peers")]
            scheme if is_read_network_scheme(scheme) => self
                .network
                .as_mut()
                .ok_or_else(|| format!("Knot has no {scheme} effect provider"))?
                .fetch(address),
            _ => Err(format!("Knot has no fetch provider for {address}")),
        }
    }

    fn cache_version(&self) -> String {
        let file = self
            .file
            .as_ref()
            .map(KnotEffectFetcher::cache_version)
            .unwrap_or_else(|| "none".into());
        #[cfg(feature = "peers")]
        let network = self
            .network
            .as_ref()
            .map(KnotEffectFetcher::cache_version)
            .unwrap_or_else(|| "none".into());
        #[cfg(not(feature = "peers"))]
        let network = "none";
        format!("knot.routed-effect-fetcher/v2;file={file};network={network}")
    }
}

#[cfg(feature = "peers")]
pub struct NetworkEffectFetcher {
    pub runtime: tokio::runtime::Runtime,
    pub max_bytes: usize,
}

#[cfg(feature = "peers")]
impl NetworkEffectFetcher {
    pub fn new(max_bytes: usize) -> Result<Self, String> {
        fetch::install_in_memory_smolweb_tofu();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| format!("could not build effect fetch runtime: {error}"))?;
        Ok(Self { runtime, max_bytes })
    }
}

#[cfg(feature = "peers")]
impl KnotEffectFetcher for NetworkEffectFetcher {
    fn fetch(&mut self, address: &str) -> Result<inker::Fetched, String> {
        let fetched = self
            .runtime
            .block_on(fetch::fetch_page_anonymous_capped(address, self.max_bytes))?;
        Ok(inker::Fetched {
            content_type: fetched.content_type,
            body: fetched.body,
        })
    }

    fn cache_version(&self) -> String {
        format!(
            "knot.anonymous-network-effect-fetcher/v1;max-bytes={}",
            self.max_bytes
        )
    }
}

pub struct RootedFileFetcher {
    root: PathBuf,
    max_bytes: usize,
}

impl RootedFileFetcher {
    pub fn new(root: &Path, max_bytes: usize) -> Result<Self, String> {
        Ok(Self {
            max_bytes,
            root: fs::canonicalize(root)
                .map_err(|error| format!("could not canonicalize file effect root: {error}"))?,
        })
    }
}

impl KnotEffectFetcher for RootedFileFetcher {
    fn fetch(&mut self, address: &str) -> Result<inker::Fetched, String> {
        let url = url::Url::parse(address)
            .map_err(|error| format!("could not parse effect address {address}: {error}"))?;
        if url.scheme() != "file" {
            return Err(format!("Knot has no fetch provider for {address}"));
        }
        if url.host_str().is_some_and(|host| host != "localhost") {
            return Err("Rooted file includes do not admit network file shares".into());
        }
        let path = url
            .to_file_path()
            .map_err(|_| format!("could not map {address} to a local file"))?;
        let path = fs::canonicalize(&path)
            .map_err(|error| format!("could not resolve {}: {error}", path.display()))?;
        if !path.starts_with(&self.root) {
            return Err(format!(
                "{} is outside the admitted Knot directory",
                path.display()
            ));
        }
        if knot_document::is_retired_knot_path(&path) {
            return Err(knot_document::RETIRED_KNOT_FORMAT.into());
        }
        let bytes = knot_file_catalog::read_file_bounded(&path, self.max_bytes)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let body = String::from_utf8(bytes).map_err(|error| error.to_string())?;
        Ok(inker::Fetched {
            content_type: content_type(&path),
            body,
        })
    }

    fn cache_version(&self) -> String {
        let root = blake3::hash(self.root.as_os_str().as_encoded_bytes());
        format!(
            "knot.rooted-file-fetcher/v1;root={root};max-bytes={}",
            self.max_bytes
        )
    }
}

pub fn content_type(path: &Path) -> Option<String> {
    match path
        .extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("gmi" | "gemini") => Some("text/gemini".into()),
        Some("md" | "markdown" | "mkd" | "mdown") => Some("text/markdown".into()),
        Some("djot") => Some("text/djot".into()),
        Some("txt") => Some("text/plain".into()),
        _ => None,
    }
}
