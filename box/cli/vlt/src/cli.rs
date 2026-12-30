use std::io::{self, BufRead, Write};
use std::path::PathBuf;

use clap::{ArgGroup, Args, Parser, Subcommand};
use unicode_width::UnicodeWidthStr;

use crate::app;
use crate::crypto;
use crate::error::{VltError, VltResult};
use crate::session::{self, LoadResult};
use crate::vault::{Item, NewItem, UpdateItem, Vault};

const GENERATED_LEN: usize = 24;
const SHORT_ID_LEN: usize = 8;

/// Local-first password manager. Without a command, opens the TUI.
#[derive(Debug, Parser)]
#[command(name = "vlt", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Add an item, asking for its password by default
    Add(AddArgs),
    /// List items without their passwords
    #[command(visible_alias = "ls")]
    List {
        /// Show only items whose title, username, URL, or group contains this text
        query: Option<String>,
    },
    /// Show one item with its password hidden
    Get {
        /// Item id, unique id prefix, or exact title
        item: String,
        /// Print only the password
        #[arg(short, long)]
        password: bool,
    },
    /// Change the given fields of an item
    Edit(EditArgs),
    /// Delete an item
    #[command(visible_alias = "delete")]
    Rm {
        /// Item id, unique id prefix, or exact title
        item: String,
        /// Delete without asking
        #[arg(short, long)]
        yes: bool,
    },
}

#[derive(Debug, Args)]
pub struct AddArgs {
    /// Item title
    title: String,
    #[arg(short, long, default_value = "")]
    username: String,
    #[arg(long, default_value = "")]
    url: String,
    /// Group path, such as work/dev
    #[arg(short, long, default_value = "")]
    group: String,
    #[arg(long, default_value = "")]
    notes: String,
    /// Read the password from the first line of standard input
    #[arg(long, conflicts_with = "generate")]
    password_stdin: bool,
    /// Store a random password without printing it
    #[arg(long)]
    generate: bool,
}

#[derive(Debug, Args)]
#[command(group(ArgGroup::new("change").required(true).multiple(true)))]
pub struct EditArgs {
    /// Item id, unique id prefix, or exact title
    item: String,
    #[arg(short, long, group = "change")]
    title: Option<String>,
    #[arg(short, long, group = "change")]
    username: Option<String>,
    #[arg(long, group = "change")]
    url: Option<String>,
    /// Group path, such as work/dev
    #[arg(short, long, group = "change")]
    group: Option<String>,
    #[arg(long, group = "change")]
    notes: Option<String>,
    /// Ask for a new password
    #[arg(short, long, group = "change", conflicts_with_all = ["password_stdin", "generate"])]
    password: bool,
    /// Read the new password from the first line of standard input
    #[arg(long, group = "change", conflicts_with = "generate")]
    password_stdin: bool,
    /// Store a new random password without printing it
    #[arg(long, group = "change")]
    generate: bool,
}

enum PasswordSource {
    Prompt,
    Stdin,
    Generate,
}

struct Session<'a> {
    vault_path: PathBuf,
    store: session::Store,
    stdin: &'a mut dyn BufRead,
    stdout: &'a mut dyn Write,
    prompt: &'a mut dyn FnMut(&str) -> io::Result<String>,
}

pub fn run(command: Command) -> VltResult<()> {
    Session {
        vault_path: app::locate_vault()?,
        store: session::Store::from_env(),
        stdin: &mut io::stdin().lock(),
        stdout: &mut io::stdout().lock(),
        prompt: &mut |label| rpassword::prompt_password(label),
    }
    .run(command)
}

impl Session<'_> {
    fn run(&mut self, command: Command) -> VltResult<()> {
        match command {
            Command::Add(args) => self.add(args),
            Command::List { query } => self.list(&query.unwrap_or_default()),
            Command::Get { item, password } => self.get(&item, password),
            Command::Edit(args) => self.edit(args),
            Command::Rm { item, yes } => self.remove(&item, yes),
        }
    }

    fn add(&mut self, args: AddArgs) -> VltResult<()> {
        let title = required("title", args.title.trim())?;
        let mut vault = self.unlock()?;
        let source = if args.generate {
            PasswordSource::Generate
        } else if args.password_stdin {
            PasswordSource::Stdin
        } else {
            PasswordSource::Prompt
        };
        let item = Item::from_new(NewItem {
            title,
            username: args.username,
            password: self.new_password(&source)?,
            url: args.url,
            notes: args.notes,
            group: args.group,
            links: Vec::new(),
        });
        let summary = describe(&item);
        vault.add_item(item);
        vault.persist()?;
        writeln!(self.stdout, "added {summary}")?;
        Ok(())
    }

    fn list(&mut self, query: &str) -> VltResult<()> {
        let vault = self.unlock()?;
        let query = query.trim().to_lowercase();
        let mut items: Vec<&Item> = vault
            .items()
            .iter()
            .filter(|i| {
                [&i.title, &i.username, &i.url, &i.group]
                    .iter()
                    .any(|field| field.to_lowercase().contains(&query))
            })
            .collect();
        items.sort_by_key(|i| (i.group.to_lowercase(), i.title.to_lowercase()));

        let mut rows = vec![["ID", "TITLE", "USERNAME", "GROUP", "URL"]];
        rows.extend(
            items
                .iter()
                .map(|i| [short_id(i), &i.title, &i.username, &i.group, &i.url]),
        );
        write_table(self.stdout, &rows)?;
        Ok(())
    }

    fn get(&mut self, selector: &str, password_only: bool) -> VltResult<()> {
        let vault = self.unlock()?;
        let item = select(&vault, selector)?;
        if password_only {
            writeln!(self.stdout, "{}", item.password)?;
            return Ok(());
        }
        for (name, value) in [
            ("id", item.id.as_str()),
            ("title", &item.title),
            ("username", &item.username),
            ("password", "******** (use --password to print it)"),
            ("url", &item.url),
            ("group", &item.group),
            ("notes", &item.notes),
        ] {
            writeln!(self.stdout, "{:<10}{value}", format!("{name}:"))?;
        }
        for link in &item.links {
            writeln!(self.stdout, "{:<10}{} {}", "link:", link.name, link.url)?;
        }
        Ok(())
    }

    fn edit(&mut self, args: EditArgs) -> VltResult<()> {
        let title = args
            .title
            .map(|t| required("title", t.trim()))
            .transpose()?;
        let mut vault = self.unlock()?;
        let id = select(&vault, &args.item)?.id.clone();
        let source = if args.generate {
            Some(PasswordSource::Generate)
        } else if args.password_stdin {
            Some(PasswordSource::Stdin)
        } else if args.password {
            Some(PasswordSource::Prompt)
        } else {
            None
        };
        let password = source.map(|s| self.new_password(&s)).transpose()?;
        let item = vault.update_item(&id, |item| {
            item.apply_update(UpdateItem {
                title,
                username: args.username,
                password,
                url: args.url,
                notes: args.notes,
                group: args.group,
                links: None,
            });
        })?;
        let summary = describe(item);
        vault.persist()?;
        writeln!(self.stdout, "updated {summary}")?;
        Ok(())
    }

    fn remove(&mut self, selector: &str, yes: bool) -> VltResult<()> {
        let mut vault = self.unlock()?;
        let item = select(&vault, selector)?;
        let (id, summary) = (item.id.clone(), describe(item));
        if !yes {
            write!(self.stdout, "delete {summary}? [y/N] ")?;
            self.stdout.flush()?;
            let answer = self.read_line()?;
            if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                return Err(VltError::InvalidInput("deletion not confirmed".into()));
            }
        }
        vault.delete_item(&id)?;
        vault.persist()?;
        writeln!(self.stdout, "deleted {summary}")?;
        Ok(())
    }

    fn unlock(&mut self) -> VltResult<Vault> {
        let path = &self.vault_path;
        if !path.exists() {
            return Err(VltError::NoVault(path.display().to_string()));
        }
        if let LoadResult::Hit { master, .. } = self.store.load(path) {
            match Vault::open_vault(path, &master) {
                Err(VltError::InvalidMasterPassword) => self.store.clear(),
                opened => return opened,
            }
        }
        let master = (self.prompt)("Master password: ")
            .map_err(|e| VltError::Prompt("master password", e))?;
        let vault = Vault::open_vault(path, &master)?;
        self.store.save(&master, path);
        Ok(vault)
    }

    fn new_password(&mut self, source: &PasswordSource) -> VltResult<String> {
        let password = match source {
            PasswordSource::Generate => crypto::generate_password(GENERATED_LEN, true, true),
            PasswordSource::Stdin => self.read_line()?,
            PasswordSource::Prompt => {
                let mut ask =
                    |label| (self.prompt)(label).map_err(|e| VltError::Prompt("item password", e));
                let password = ask("Item password: ")?;
                if password != ask("Repeat item password: ")? {
                    return Err(VltError::InvalidInput("passwords do not match".into()));
                }
                password
            }
        };
        required("password", &password)
    }

    fn read_line(&mut self) -> VltResult<String> {
        let mut line = String::new();
        self.stdin.read_line(&mut line)?;
        Ok(line.trim_end_matches(['\r', '\n']).to_string())
    }
}

fn required(name: &str, value: &str) -> VltResult<String> {
    if value.is_empty() {
        return Err(VltError::InvalidInput(format!("{name} is required")));
    }
    Ok(value.to_string())
}

fn short_id(item: &Item) -> &str {
    item.id.get(..SHORT_ID_LEN).unwrap_or(&item.id)
}

fn describe(item: &Item) -> String {
    format!("{} ({})", item.title, short_id(item))
}

/// An exact id or title wins over an id prefix, so a title that looks like hex
/// stays reachable.
fn select<'a>(vault: &'a Vault, selector: &str) -> VltResult<&'a Item> {
    let selector = selector.trim();
    if selector.is_empty() {
        return Err(VltError::InvalidInput("item is required".into()));
    }
    let title = selector.to_lowercase();
    let mut found: Vec<&Item> = vault
        .items()
        .iter()
        .filter(|i| i.id == selector || i.title.trim().to_lowercase() == title)
        .collect();
    if found.is_empty() {
        found = vault
            .items()
            .iter()
            .filter(|i| i.id.starts_with(selector))
            .collect();
    }
    match found.as_slice() {
        [] => Err(VltError::ItemNotFound(selector.to_string())),
        [item] => Ok(item),
        many => Err(VltError::AmbiguousItem(
            selector.to_string(),
            many.iter()
                .map(|i| i.id.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        )),
    }
}

fn write_table(out: &mut dyn Write, rows: &[[&str; 5]]) -> io::Result<()> {
    let widths: [usize; 5] =
        std::array::from_fn(|col| rows.iter().map(|row| row[col].width()).max().unwrap_or(0));
    for row in rows {
        let mut line = String::new();
        for (cell, width) in row.iter().zip(widths) {
            line.push_str(cell);
            line.push_str(&" ".repeat(width - cell.width() + 2));
        }
        writeln!(out, "{}", line.trim_end())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, master, new_item, random_secret, store};
    use clap::CommandFactory;
    use std::iter;

    struct Run {
        result: VltResult<()>,
        out: String,
        asked: usize,
    }

    fn vault_dir(titles: &[&str]) -> TempDir {
        let dir = TempDir::new();
        let mut vault = Vault::create(&dir.vault_path(), master()).unwrap();
        for title in titles {
            vault.add_item(Item::from_new(new_item(title, "work")));
        }
        vault.persist().unwrap();
        dir
    }

    fn unlocked_dir(titles: &[&str]) -> TempDir {
        let dir = vault_dir(titles);
        store(&dir).save(master(), &dir.vault_path());
        dir
    }

    fn vlt(dir: &TempDir, argv: &[&str], stdin: &str, answers: &[&str]) -> Run {
        let command = Cli::try_parse_from(iter::once(&"vlt").chain(argv))
            .unwrap()
            .command
            .unwrap();
        let mut asked = 0;
        let mut out = Vec::new();
        let result = Session {
            vault_path: dir.vault_path(),
            store: store(dir),
            stdin: &mut stdin.as_bytes(),
            stdout: &mut out,
            prompt: &mut |_| {
                let answer = answers
                    .get(asked)
                    .map(ToString::to_string)
                    .ok_or_else(|| io::Error::other("no tty"));
                asked += 1;
                answer
            },
        }
        .run(command);
        Run {
            result,
            out: String::from_utf8(out).unwrap(),
            asked,
        }
    }

    fn items(dir: &TempDir) -> Vec<Item> {
        Vault::open_vault(&dir.vault_path(), master())
            .unwrap()
            .items()
            .to_vec()
    }

    fn rejected(argv: &[&str]) -> bool {
        Cli::try_parse_from(iter::once(&"vlt").chain(argv)).is_err()
    }

    #[test]
    fn command_line_contract() {
        Cli::command().debug_assert();
        assert!(Cli::try_parse_from(["vlt"]).unwrap().command.is_none());
        assert!(rejected(&["add", "t", "--password", "x"]));
        assert!(rejected(&["add", "t", "--generate", "--password-stdin"]));
        assert!(rejected(&["edit", "t"]));
        assert!(rejected(&["edit", "t", "--password", "--generate"]));
        assert!(!rejected(&["edit", "t", "-u", "octo", "--generate"]));
        assert!(!rejected(&["ls"]) && !rejected(&["delete", "t"]));
    }

    #[test]
    fn add_prompts_for_master_once_and_stores_every_field() {
        let dir = vault_dir(&[]);
        let secret = random_secret(12);
        let argv = [
            "add",
            "Example",
            "-u",
            "octo",
            "--url",
            "https://example.com",
            "-g",
            "work",
            "--notes",
            "n",
        ];
        let first = vlt(&dir, &argv, "", &[master(), &secret, &secret]);
        first.result.unwrap();
        assert_eq!(first.asked, 3);
        assert!(first.out.starts_with("added Example ("));
        assert!(!first.out.contains(&secret));

        let second = vlt(&dir, &["add", "Second"], "", &[&secret, &secret]);
        second.result.unwrap();
        assert_eq!(second.asked, 2);

        let items = items(&dir);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].username, "octo");
        assert_eq!(items[0].url, "https://example.com");
        assert_eq!(items[0].group, "work");
        assert_eq!(items[0].notes, "n");
        assert_eq!(items[0].password, secret);
    }

    #[test]
    fn add_reads_only_the_first_stdin_line() {
        let dir = unlocked_dir(&[]);
        let input = " a b \r\nignored\n";
        vlt(&dir, &["add", "x", "--password-stdin"], input, &[])
            .result
            .unwrap();
        assert_eq!(items(&dir)[0].password, " a b ");
    }

    #[test]
    fn add_rejects_blank_title_mismatch_and_empty_password() {
        let dir = unlocked_dir(&[]);
        for (argv, answers) in [
            (vec!["add", " "], vec![]),
            (vec!["add", "x"], vec!["a", "b"]),
            (vec!["add", "x", "--password-stdin"], vec![]),
        ] {
            let run = vlt(&dir, &argv, "", &answers);
            assert!(matches!(run.result, Err(VltError::InvalidInput(_))));
        }
        assert!(items(&dir).is_empty());
    }

    #[test]
    fn list_filters_sorts_and_hides_passwords() {
        let dir = unlocked_dir(&["Beta", "alpha", "한글"]);
        let all = vlt(&dir, &["list"], "", &[]).out;
        let lines: Vec<&str> = all.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].starts_with("ID"));
        assert!(lines[1].contains("alpha") && lines[2].contains("Beta"));
        assert!(!all.contains("-pw"));

        let filtered = vlt(&dir, &["ls", "BETA"], "", &[]).out;
        assert_eq!(filtered.lines().count(), 2);
        assert_eq!(vlt(&dir, &["ls", "none"], "", &[]).out.lines().count(), 1);
    }

    #[test]
    fn get_hides_the_password_unless_asked() {
        let dir = unlocked_dir(&["Alpha"]);
        let shown = vlt(&dir, &["get", "alpha"], "", &[]).out;
        assert!(shown.contains("alpha-user") && !shown.contains("Alpha-pw"));
        let id = items(&dir)[0].id.clone();
        for selector in [id.as_str(), &id[..SHORT_ID_LEN]] {
            let run = vlt(&dir, &["get", selector, "--password"], "", &[]);
            assert_eq!(run.out, "Alpha-pw\n");
        }
    }

    #[test]
    fn edit_changes_only_the_given_fields() {
        let dir = unlocked_dir(&["Alpha", "Beta"]);
        let argv = [
            "edit",
            "Alpha",
            "-t",
            "Gamma",
            "--url",
            "https://example.com",
        ];
        let run = vlt(&dir, &argv, "", &[]);
        run.result.unwrap();
        assert!(run.out.starts_with("updated Gamma ("));
        let edited = &items(&dir)[0];
        assert_eq!(edited.title, "Gamma");
        assert_eq!(edited.url, "https://example.com");
        assert_eq!(edited.username, "alpha-user");
        assert_eq!(edited.password, "Alpha-pw");
        assert_eq!(items(&dir)[1].title, "Beta");
    }

    #[test]
    fn edit_takes_a_new_password_from_each_source() {
        let dir = unlocked_dir(&["Alpha"]);
        let password = || items(&dir)[0].password.clone();
        vlt(&dir, &["edit", "Alpha", "-p"], "", &["n1", "n1"])
            .result
            .unwrap();
        assert_eq!(password(), "n1");
        vlt(&dir, &["edit", "Alpha", "--password-stdin"], "n2\n", &[])
            .result
            .unwrap();
        assert_eq!(password(), "n2");
        vlt(&dir, &["edit", "Alpha", "--generate"], "", &[])
            .result
            .unwrap();
        assert_eq!(password().len(), GENERATED_LEN);
        let blank = vlt(&dir, &["edit", "Alpha", "-t", " "], "", &[]);
        assert!(matches!(blank.result, Err(VltError::InvalidInput(_))));
    }

    #[test]
    fn rm_deletes_only_after_confirmation() {
        let dir = unlocked_dir(&["Alpha", "Beta"]);
        for answer in ["", "n\n"] {
            let run = vlt(&dir, &["rm", "Alpha"], answer, &[]);
            assert!(matches!(run.result, Err(VltError::InvalidInput(_))));
        }
        assert_eq!(items(&dir).len(), 2);
        vlt(&dir, &["rm", "Alpha"], "y\n", &[]).result.unwrap();
        vlt(&dir, &["rm", "Beta", "--yes"], "", &[]).result.unwrap();
        assert!(items(&dir).is_empty());
    }

    #[test]
    fn selector_rejects_unknown_blank_and_ambiguous_items() {
        let dir = unlocked_dir(&["Alpha", "alpha"]);
        let get = |selector| vlt(&dir, &["get", selector], "", &[]).result;
        assert!(matches!(get("nope"), Err(VltError::ItemNotFound(_))));
        assert!(matches!(get(" "), Err(VltError::InvalidInput(_))));
        let Err(VltError::AmbiguousItem(_, ids)) = get("Alpha") else {
            panic!("expected an ambiguous match");
        };
        assert!(items(&dir).iter().all(|i| ids.contains(&i.id)));
    }

    #[test]
    fn missing_vault_is_reported_before_any_prompt() {
        let dir = TempDir::new();
        let run = vlt(&dir, &["list"], "", &[]);
        assert!(matches!(run.result, Err(VltError::NoVault(_))));
        assert_eq!(run.asked, 0);
    }

    #[test]
    fn stale_session_falls_back_to_the_prompt() {
        let dir = vault_dir(&[]);
        store(&dir).save(&random_secret(16), &dir.vault_path());
        let run = vlt(&dir, &["list"], "", &[master()]);
        run.result.unwrap();
        assert_eq!(run.asked, 1);
    }

    #[test]
    fn locked_vault_reports_missing_terminal_and_wrong_master() {
        let dir = vault_dir(&[]);
        let run = vlt(&dir, &["list"], "", &[]);
        let message = run.result.unwrap_err().to_string();
        assert!(message.contains("master password"), "{message}");
        let wrong = random_secret(16);
        assert!(matches!(
            vlt(&dir, &["list"], "", &[&wrong]).result,
            Err(VltError::InvalidMasterPassword)
        ));
    }
}
