use semver::Version;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RepositoryInfo {
    pub name: String,
    pub arch: String,
    pub description: String,
    pub package_count: usize,
    pub source_count: usize,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Package {
    pub name: String,
    pub author: String,
    pub version: Version,
    pub src: Source,
    pub checksum: String,
    #[serde(default)]
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Source {
    #[serde(rename = "type")]
    pub source_type: String,
    pub url: String,
    pub checksum: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Dependency {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RepositoryConfig {
    pub name: String,
    pub arch: String,
    pub description: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct PackageDbEntry {
    pub packagename: String,
    pub pkgver: String,
    pub url: String,
}

#[derive(Debug, Serialize, Clone)]
pub struct SourceDbEntry {
    pub packagename: String,
    pub pkgver: String,
    pub url: String,
}
