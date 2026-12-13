//! Importing logins from the CSV files other password managers and browsers export.
//!
//! Columns are found by their header names, so files from Chrome, Edge, Brave, Opera,
//! Firefox, Safari, Bitwarden, 1Password, LastPass, Proton Pass, Dashlane and KeePass all
//! work. Rows without a password are skipped.

use zeroize::Zeroize;

use super::autofill::site_from_input;
use super::vault::Entry;

/// Header names (lower case) for each field, most specific first.
const SITE: &[&str] = &[
    "url",
    "login_uri",
    "website",
    "web site",
    "login url",
    "uri",
];
const USERNAME: &[&str] = &[
    "username",
    "login_username",
    "user name",
    "login name",
    "login",
    "email",
];
const PASSWORD: &[&str] = &["password", "login_password"];
const NOTES: &[&str] = &["notes", "note", "extra", "comments"];
const NAME: &[&str] = &["name", "title", "account"];

/// Split CSV text into rows of fields (RFC 4180: commas, quotes, doubled quotes, line
/// breaks inside quotes).
fn rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

/// Read the logins in a CSV export. The text is wiped from memory afterwards.
pub fn parse_csv(mut text: String) -> Result<Vec<Entry>, String> {
    let result = parse(text.trim_start_matches('\u{feff}'));
    text.zeroize();
    result
}

fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut rows = rows(text).into_iter();
    let header: Vec<String> = rows
        .next()
        .ok_or("the file is empty")?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let column = |names: &[&str]| {
        names
            .iter()
            .find_map(|name| header.iter().position(|h| h == name))
    };
    let password =
        column(PASSWORD).ok_or("no \"password\" column: is this a password export (.csv)?")?;
    let (site, username, notes, name) =
        (column(SITE), column(USERNAME), column(NOTES), column(NAME));
    let mut entries = Vec::new();
    for mut row in rows {
        let mut take = |i: Option<usize>| {
            i.and_then(|i| row.get_mut(i))
                .map(std::mem::take)
                .unwrap_or_default()
        };
        let pw = take(Some(password));
        if pw.is_empty() {
            continue;
        }
        let url = take(site);
        let title = take(name);
        let site = if url.trim().is_empty() {
            title.trim().to_owned()
        } else {
            site_from_input(&url)
        };
        let username = take(username);
        let notes = take(notes);
        entries.push(Entry::new(site, username, pw, notes));
        for field in &mut row {
            field.zeroize();
        }
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_export() {
        let csv = "name,url,username,password,note\r\n\
            example.com,https://example.com/login,mason,\"p,a\"\"ss\",\r\n\
            empty,https://empty.example,,,\r\n";
        let entries = parse_csv(csv.to_owned()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].site, "https://example.com");
        assert_eq!(entries[0].username, "mason");
        assert_eq!(entries[0].password, "p,a\"ss");
    }

    #[test]
    fn firefox_export_with_bom() {
        let csv = "\u{feff}\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\"\n\
            \"https://accounts.example.org:8443\",\"me@example.org\",\"secret\",,\"https://accounts.example.org\",\"{x}\"\n";
        let entries = parse_csv(csv.to_owned()).unwrap();
        assert_eq!(entries[0].site, "https://accounts.example.org:8443");
        assert_eq!(entries[0].username, "me@example.org");
    }

    #[test]
    fn bitwarden_export_with_multiline_notes() {
        let csv = "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
            ,,login,GitHub,\"two\nlines\",,0,https://github.com/session,octo,hunter2,\n\
            ,,note,Just a note,text,,0,,,,\n";
        let entries = parse_csv(csv.to_owned()).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].site, "https://github.com");
        assert_eq!(entries[0].notes, "two\nlines");
    }

    #[test]
    fn keepass_and_missing_url() {
        let csv = "\"Account\",\"Login Name\",\"Password\",\"Web Site\",\"Comments\"\n\
            \"Router\",\"admin\",\"pw\",\"\",\"\"\n";
        let entries = parse_csv(csv.to_owned()).unwrap();
        assert_eq!(entries[0].site, "Router");
        assert_eq!(entries[0].username, "admin");
    }

    #[test]
    fn not_a_password_file() {
        assert!(parse_csv("a,b\n1,2\n".to_owned()).is_err());
        assert!(parse_csv(String::new()).is_err());
    }
}
