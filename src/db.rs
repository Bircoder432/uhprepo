use anyhow::Result;
use glob::glob;
use rusqlite::{Connection, OpenFlags};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::Path;
use tokio::fs as tokio_fs;
use tokio::fs::read_dir;

use crate::package::{Package, PackageDbEntry, RepositoryConfig, RepositoryInfo, SourceDbEntry};

const DB_FILENAME: &str = "repository.db";

pub async fn init_repository(base_path: &str, config: RepositoryConfig) -> Result<()> {
    let base_path = Path::new(base_path);

    // Создаем структуру директорий
    let arch_path = base_path.join("repo").join(&config.arch);
    fs::create_dir_all(arch_path.join("packages"))?;
    fs::create_dir_all(arch_path.join("sources"))?;

    // Создаем info.json
    let repo_info = RepositoryInfo {
        name: config.name.clone(),
        arch: config.arch.clone(),
        description: config.description,
        package_count: 0,
        source_count: 0,
    };

    let info_path = arch_path.join("info.json");
    let info_json = serde_json::to_string_pretty(&repo_info)?;
    fs::write(&info_path, info_json)?;

    // Создаем SQLite базу данных
    let db_path = arch_path.join(DB_FILENAME);
    init_database(&db_path).await?;

    println!("Repository initialized at: {}", base_path.display());
    println!("Architecture: {}", config.arch);
    println!("Name: {}", config.name);
    println!("Database: {}", db_path.display());

    Ok(())
}

async fn init_database(db_path: &Path) -> Result<()> {
    // Создаем директорию если не существует
    if let Some(parent) = db_path.parent() {
        fs::create_dir_all(parent)?;
    }

    // Создаем базу данных с помощью rusqlite
    let mut conn = Connection::open_with_flags(
        db_path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    )?;

    // Создаем таблицу пакетов
    conn.execute(
        "CREATE TABLE IF NOT EXISTS packages (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            packagename TEXT NOT NULL,
            pkgver TEXT NOT NULL,
            url TEXT NOT NULL,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        [],
    )?;

    // Создаем таблицу исходных кодов
    conn.execute(
        "CREATE TABLE IF NOT EXISTS sources (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            packagename TEXT NOT NULL,
            pkgver TEXT NOT NULL,
            url TEXT NOT NULL,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        [],
    )?;

    // Создаем индексы для быстрого поиска
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_packages_name ON packages(packagename)",
        [],
    )?;

    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_sources_name ON sources(packagename)",
        [],
    )?;

    Ok(())
}

pub async fn generate_databases(base_path: &str, base_url: &str, force: bool) -> Result<()> {
    let base_path = Path::new(base_path);

    // Ищем все архитектуры
    let arch_pattern = base_path.join("repo").join("*");
    let arch_paths: Vec<_> = glob(arch_pattern.to_str().unwrap())?
        .filter_map(Result::ok)
        .filter(|p| p.is_dir())
        .collect();

    if arch_paths.is_empty() {
        println!("No architectures found. Run 'uhprepo init' first.");
        return Ok(());
    }

    for arch_path in arch_paths {
        let arch = arch_path.file_name().unwrap().to_str().unwrap();
        println!("Processing architecture: {}", arch);

        let db_path = arch_path.join(DB_FILENAME);

        // Если база данных не существует, создаем ее
        if !db_path.exists() {
            println!("Database not found, creating new one...");
            init_database(&db_path).await?;
        }

        let mut conn = Connection::open(&db_path)?;

        // Проверяем нужно ли обновлять (если не форсировано)
        if !force && !should_regenerate(&arch_path).await? {
            println!("No changes detected for {}, skipping...", arch);
            continue;
        }

        // Генерируем packages данные
        let packages_db = generate_packages_db(&arch_path, base_url, arch).await?;
        update_packages_table(&mut conn, &packages_db).await?;
        println!("Updated packages table with {} entries", packages_db.len());

        // Генерируем sources данные
        let sources_db = generate_sources_db(&arch_path, base_url, arch).await?;
        update_sources_table(&mut conn, &sources_db).await?;
        println!("Updated sources table with {} entries", sources_db.len());

        // Обновляем info.json
        update_info_json(&arch_path, packages_db.len(), sources_db.len()).await?;

        // Сохраняем хеш текущего состояния
        update_state_hash(&arch_path).await?;
    }

    Ok(())
}

async fn should_regenerate(arch_path: &Path) -> Result<bool> {
    let state_file = arch_path.join(".state_hash");

    if !state_file.exists() {
        return Ok(true);
    }

    let current_hash = calculate_directory_hash(arch_path).await?;
    let stored_hash = tokio_fs::read_to_string(&state_file)
        .await
        .unwrap_or_default();

    Ok(current_hash != stored_hash)
}

async fn calculate_directory_hash(arch_path: &Path) -> Result<String> {
    let mut hasher = DefaultHasher::new();

    // Хешируем packages
    let packages_dir = arch_path.join("packages");
    if packages_dir.exists() {
        hash_directory(&packages_dir, &mut hasher).await?;
    }

    // Хешируем sources
    let sources_dir = arch_path.join("sources");
    if sources_dir.exists() {
        hash_directory(&sources_dir, &mut hasher).await?;
    }

    Ok(hasher.finish().to_string())
}

async fn hash_directory(dir: &Path, hasher: &mut DefaultHasher) -> Result<()> {
    let mut stack = vec![dir.to_path_buf()];

    while let Some(current_dir) = stack.pop() {
        let mut entries = read_dir(&current_dir).await?;

        while let Some(entry) = entries.next_entry().await? {
            let path = entry.path();

            if path.is_dir() {
                stack.push(path);
            } else {
                // хеширование файла
                if let Ok(metadata) = tokio_fs::metadata(&path).await {
                    metadata.len().hash(hasher);
                    if let Ok(modified) = metadata.modified() {
                        modified.hash(hasher);
                    }
                }
            }
        }
    }
    Ok(())
}

async fn update_state_hash(arch_path: &Path) -> Result<()> {
    let state_file = arch_path.join(".state_hash");
    let current_hash = calculate_directory_hash(arch_path).await?;
    tokio_fs::write(state_file, current_hash).await?;
    Ok(())
}

async fn update_packages_table(conn: &mut Connection, packages: &[PackageDbEntry]) -> Result<()> {
    let tx = conn.transaction()?;

    // Очищаем таблицу перед обновлением
    tx.execute("DELETE FROM packages", [])?;

    // Вставляем новые данные
    for package in packages {
        tx.execute(
            "INSERT INTO packages (packagename, pkgver, url) VALUES (?, ?, ?)",
            &[&package.packagename, &package.pkgver, &package.url],
        )?;
    }

    tx.commit()?;
    Ok(())
}

async fn update_sources_table(conn: &mut Connection, sources: &[SourceDbEntry]) -> Result<()> {
    let tx = conn.transaction()?;

    // Очищаем таблицу перед обновлением
    tx.execute("DELETE FROM sources", [])?;

    // Вставляем новые данные
    for source in sources {
        tx.execute(
            "INSERT INTO sources (packagename, pkgver, url) VALUES (?, ?, ?)",
            &[&source.packagename, &source.pkgver, &source.url],
        )?;
    }

    tx.commit()?;
    Ok(())
}

async fn generate_packages_db(
    arch_path: &Path,
    base_url: &str,
    arch: &str,
) -> Result<Vec<PackageDbEntry>> {
    let packages_dir = arch_path.join("packages");
    let mut packages_db = Vec::new();

    if !packages_dir.exists() {
        return Ok(packages_db);
    }

    // Ищем все .uhp файлы
    let pattern = packages_dir.join("*.uhp");
    let uhp_files: Vec<_> = glob(pattern.to_str().unwrap())?
        .filter_map(Result::ok)
        .collect();

    for uhp_file in uhp_files {
        if let Some(file_name) = uhp_file.file_name().and_then(|n| n.to_str()) {
            let package_base_name = file_name.strip_suffix(".uhp").unwrap_or(file_name);

            // Ищем соответствующий .toml файл
            let toml_file = packages_dir.join(format!("{}.toml", package_base_name));
            if toml_file.exists() {
                match parse_package_metadata(&toml_file).await {
                    Ok(package) => {
                        let version_string = package.version.to_string();
                        let url = format!("{}/repo/{}/packages/{}", base_url, arch, file_name);

                        packages_db.push(PackageDbEntry {
                            packagename: package.name,
                            pkgver: version_string,
                            url,
                        });
                    }
                    Err(e) => {
                        println!(
                            "Warning: Failed to parse metadata for {}: {}",
                            package_base_name, e
                        );
                    }
                }
            } else {
                println!(
                    "Warning: No metadata found for package {}",
                    package_base_name
                );
            }
        }
    }

    Ok(packages_db)
}

async fn generate_sources_db(
    arch_path: &Path,
    base_url: &str,
    arch: &str,
) -> Result<Vec<SourceDbEntry>> {
    let sources_dir = arch_path.join("sources");
    let mut sources_db = Vec::new();

    if !sources_dir.exists() {
        return Ok(sources_db);
    }

    // Ищем все директории в sources
    let pattern = sources_dir.join("*");
    let source_dirs: Vec<_> = glob(pattern.to_str().unwrap())?
        .filter_map(Result::ok)
        .filter(|p| p.is_dir())
        .collect();

    for source_dir in source_dirs {
        if let Some(package_name) = source_dir.file_name().and_then(|n| n.to_str()) {
            // Проверяем наличие uhpbuild файла
            let uhpbuild_file = source_dir.join("uhpbuild");
            if uhpbuild_file.exists() {
                // Пытаемся найти метаданные пакета
                let metadata_file = source_dir.join("uhp.toml");
                if metadata_file.exists() {
                    match parse_package_metadata(&metadata_file).await {
                        Ok(package) => {
                            let version_string = package.version.to_string();
                            let url = format!(
                                "{}/repo/{}/sources/{}/uhpbuild",
                                base_url, arch, package_name
                            );

                            sources_db.push(SourceDbEntry {
                                packagename: package.name,
                                pkgver: version_string,
                                url,
                            });
                        }
                        Err(e) => {
                            println!(
                                "Warning: Failed to parse metadata for source {}: {}",
                                package_name, e
                            );
                            // Если не получилось распарсить метаданные, используем имя директории
                            let url = format!(
                                "{}/repo/{}/sources/{}/uhpbuild",
                                base_url, arch, package_name
                            );
                            sources_db.push(SourceDbEntry {
                                packagename: package_name.to_string(),
                                pkgver: "latest".to_string(),
                                url,
                            });
                        }
                    }
                } else {
                    // Если метаданных нет, используем имя директории
                    let url = format!(
                        "{}/repo/{}/sources/{}/uhpbuild",
                        base_url, arch, package_name
                    );
                    sources_db.push(SourceDbEntry {
                        packagename: package_name.to_string(),
                        pkgver: "latest".to_string(),
                        url,
                    });
                }
            }
        }
    }

    Ok(sources_db)
}

async fn parse_package_metadata(toml_path: &Path) -> Result<Package> {
    let content = tokio_fs::read_to_string(toml_path).await?;
    let package: Package = toml::from_str(&content)?;
    Ok(package)
}

async fn update_info_json(
    arch_path: &Path,
    package_count: usize,
    source_count: usize,
) -> Result<()> {
    let info_path = arch_path.join("info.json");

    if info_path.exists() {
        let info_content = tokio_fs::read_to_string(&info_path).await?;
        let mut repo_info: RepositoryInfo = serde_json::from_str(&info_content)?;

        repo_info.package_count = package_count;
        repo_info.source_count = source_count;

        let updated_info = serde_json::to_string_pretty(&repo_info)?;
        tokio_fs::write(info_path, updated_info).await?;
    }

    Ok(())
}

// Дополнительные функции для работы с базой данных
pub async fn query_packages(
    db_path: &Path,
    package_name: Option<&str>,
) -> Result<Vec<PackageDbEntry>> {
    let mut conn = Connection::open(db_path)?;
    let mut query = "SELECT packagename, pkgver, url FROM packages".to_string();
    let mut params = vec![];

    if let Some(name) = package_name {
        query.push_str(" WHERE packagename = ?");
        params.push(name);
    }

    query.push_str(" ORDER BY packagename, pkgver");

    let mut stmt = conn.prepare(&query)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params))?;

    let mut packages = Vec::new();
    while let Some(row) = rows.next()? {
        packages.push(PackageDbEntry {
            packagename: row.get(0)?,
            pkgver: row.get(1)?,
            url: row.get(2)?,
        });
    }

    Ok(packages)
}

pub async fn query_sources(
    db_path: &Path,
    package_name: Option<&str>,
) -> Result<Vec<SourceDbEntry>> {
    let mut conn = Connection::open(db_path)?;
    let mut query = "SELECT packagename, pkgver, url FROM sources".to_string();
    let mut params = vec![];

    if let Some(name) = package_name {
        query.push_str(" WHERE packagename = ?");
        params.push(name);
    }

    query.push_str(" ORDER BY packagename, pkgver");

    let mut stmt = conn.prepare(&query)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params))?;

    let mut sources = Vec::new();
    while let Some(row) = rows.next()? {
        sources.push(SourceDbEntry {
            packagename: row.get(0)?,
            pkgver: row.get(1)?,
            url: row.get(2)?,
        });
    }

    Ok(sources)
}

pub async fn list_architectures(base_path: &str) -> Result<Vec<String>> {
    let base_path = Path::new(base_path);
    let repo_path = base_path.join("repo");

    if !repo_path.exists() {
        return Ok(Vec::new());
    }

    let arch_pattern = repo_path.join("*");
    let arch_paths: Vec<_> = glob(arch_pattern.to_str().unwrap())?
        .filter_map(Result::ok)
        .filter(|p| p.is_dir())
        .collect();

    let architectures: Vec<String> = arch_paths
        .into_iter()
        .filter_map(|p| {
            p.file_name()
                .and_then(|n| n.to_str().map(|s| s.to_string()))
        })
        .collect();

    Ok(architectures)
}

pub async fn get_repository_info(base_path: &str, arch: &str) -> Result<RepositoryInfo> {
    let base_path = Path::new(base_path);
    let info_path = base_path.join("repo").join(arch).join("info.json");

    if !info_path.exists() {
        anyhow::bail!("Repository info not found for architecture: {}", arch);
    }

    let info_content = tokio_fs::read_to_string(info_path).await?;
    let repo_info: RepositoryInfo = serde_json::from_str(&info_content)?;

    Ok(repo_info)
}

pub async fn clean_database(base_path: &str, arch: &str, remove_files: bool) -> Result<()> {
    let base_path = Path::new(base_path);
    let db_path = base_path.join("repo").join(arch).join(DB_FILENAME);

    if !db_path.exists() {
        anyhow::bail!("Database not found for architecture: {}", arch);
    }

    let mut conn = Connection::open(&db_path)?;

    // Очищаем таблицы
    conn.execute("DELETE FROM packages", [])?;
    conn.execute("DELETE FROM sources", [])?;

    // Обновляем info.json
    let info_path = base_path.join("repo").join(arch).join("info.json");
    if info_path.exists() {
        let info_content = tokio_fs::read_to_string(&info_path).await?;
        let mut repo_info: RepositoryInfo = serde_json::from_str(&info_content)?;

        repo_info.package_count = 0;
        repo_info.source_count = 0;

        let updated_info = serde_json::to_string_pretty(&repo_info)?;
        tokio_fs::write(info_path, updated_info).await?;
    }

    // Удаляем файлы если нужно
    if remove_files {
        let packages_dir = base_path.join("repo").join(arch).join("packages");
        let sources_dir = base_path.join("repo").join(arch).join("sources");

        if packages_dir.exists() {
            tokio_fs::remove_dir_all(&packages_dir).await?;
            tokio_fs::create_dir_all(&packages_dir).await?;
        }

        if sources_dir.exists() {
            tokio_fs::remove_dir_all(&sources_dir).await?;
            tokio_fs::create_dir_all(&sources_dir).await?;
        }
    }

    Ok(())
}
