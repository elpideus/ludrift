//! Windows Installer packages (.msi): a database of what they install and where.

use crate::{Kind, Look, plain_text};
use msi::{Select, Value};
use std::collections::BTreeMap;
use std::path::Path;

type Package = msi::Package<std::fs::File>;

/// Names packages give the folder they install to.
const USUAL: [&str; 7] = [
    "INSTALLDIR",
    "APPLICATIONFOLDER",
    "INSTALLFOLDER",
    "APPDIR",
    "INSTALLLOCATION",
    "INSTALL_ROOT",
    "TARGETDIR",
];

pub fn look(file: &Path) -> Result<Look, String> {
    let mut package = msi::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut look = Look::new(file, Kind::Msi, String::new());
    let properties: BTreeMap<String, String> =
        table(&mut package, "Property", &["Property", "Value"])
            .into_iter()
            .filter_map(|r| Some((text(&r[0])?, text(&r[1])?)))
            .collect();
    let of = |k: &str| properties.get(k).map(|v| v.trim().to_string());
    look.name = of("ProductName")
        .map(|n| crate::clean_name(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| crate::clean_name(&crate::stem(file)));
    look.publisher = of("Manufacturer");
    look.version = of("ProductVersion");
    look.size_bytes = Some(
        table(&mut package, "File", &["FileSize"])
            .iter()
            .filter_map(|r| r[0].as_int())
            .filter_map(|n| u64::try_from(n).ok())
            .sum(),
    )
    .filter(|n| *n > 0);
    let folders: Vec<String> = table(&mut package, "Directory", &["Directory"])
        .iter()
        .filter_map(|r| text(&r[0]))
        .collect();
    look.folder_property = folder_property(of("WIXUI_INSTALLDIR"), &folders);
    look.license = license(&mut package);
    Ok(look)
}

/// The property that takes the folder: the one its own window asks for, else a usual one.
/// Windows Installer only takes one in capitals from the command line.
fn folder_property(asked: Option<String>, folders: &[String]) -> Option<String> {
    asked.filter(|p| *p == p.to_uppercase()).or_else(|| {
        USUAL
            .iter()
            .find(|u| folders.iter().any(|f| f == *u))
            .map(|u| u.to_string())
    })
}

/// The license its window shows: the longest RTF text of a dialog.
fn license(package: &mut Package) -> Option<String> {
    table(package, "Control", &["Type", "Text"])
        .iter()
        .filter(|r| r[0].as_str() == Some("ScrollableText"))
        .filter_map(|r| text(&r[1]))
        .max_by_key(String::len)
        .map(|t| plain_text(&t))
        .filter(|t| !t.is_empty())
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

/// Some columns of a table; none when it hasn't it.
fn table(package: &mut Package, name: &str, columns: &[&str]) -> Vec<Vec<Value>> {
    let has = package
        .get_table(name)
        .is_some_and(|t| columns.iter().all(|c| t.has_column(c)));
    if !has {
        return Vec::new();
    }
    package
        .select_rows(Select::table(name).columns(columns))
        .map(|rows| {
            rows.map(|r| (0..columns.len()).map(|i| r[i].clone()).collect())
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use msi::{Column, Insert, PackageType};

    fn package(at: &Path) {
        let f = std::fs::File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(at)
            .unwrap();
        let mut p = msi::Package::create(PackageType::Installer, f).unwrap();
        let mut add = |name: &str, columns: Vec<Column>, rows: Vec<Vec<Value>>| {
            p.create_table(name, columns).unwrap();
            p.insert_rows(Insert::into(name).rows(rows)).unwrap();
        };
        let s = |t: &str| Value::Str(t.into());
        add(
            "Property",
            vec![
                Column::build("Property").primary_key().id_string(72),
                Column::build("Value").text_string(0),
            ],
            vec![
                vec![s("ProductName"), s("Cave Story Setup")],
                vec![s("Manufacturer"), s("Pixel")],
                vec![s("ProductVersion"), s("1.0.0")],
            ],
        );
        add(
            "File",
            vec![
                Column::build("File").primary_key().id_string(72),
                Column::build("FileSize").int32(),
            ],
            vec![vec![s("a"), Value::Int(1000)], vec![s("b"), Value::Int(24)]],
        );
        add(
            "Directory",
            vec![Column::build("Directory").primary_key().id_string(72)],
            vec![vec![s("TARGETDIR")], vec![s("INSTALLDIR")]],
        );
        p.flush().unwrap();
    }

    #[test]
    fn a_package_tells_its_name_size_and_folder() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("cave.msi");
        package(&f);
        let l = crate::look(&f).unwrap();
        assert_eq!((l.kind, l.by_itself), (Kind::Msi, true));
        assert_eq!(l.name, "Cave Story");
        assert_eq!(l.publisher.as_deref(), Some("Pixel"));
        assert_eq!(l.version.as_deref(), Some("1.0.0"));
        assert_eq!(l.size_bytes, Some(1024));
        assert_eq!(l.folder_property.as_deref(), Some("INSTALLDIR"));
        assert_eq!(l.license, None);
    }

    #[test]
    fn the_folder_goes_where_its_own_window_puts_it() {
        let f = |asked: Option<&str>, all: &[&str]| {
            let all: Vec<String> = all.iter().map(|s| s.to_string()).collect();
            folder_property(asked.map(str::to_string), &all)
        };
        assert_eq!(
            f(Some("GAMEDIR"), &["TARGETDIR"]).as_deref(),
            Some("GAMEDIR")
        );
        // one that isn't in capitals can't be told
        assert_eq!(
            f(Some("GameDir"), &["TARGETDIR"]).as_deref(),
            Some("TARGETDIR")
        );
        assert_eq!(f(None, &["Other"]), None);
    }
}
