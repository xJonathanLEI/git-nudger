use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use chrono::{DateTime, FixedOffset, NaiveTime, Timelike};
use clap::Parser;

/// A CLI tool for adjusting Git commit timestamps to fall within a specified time range.
#[derive(Parser, Debug)]
#[command(name = "git-nudger")]
#[command(
    about = "Clean up a Git repository by adjusting commit timestamps to fall within a specified UTC time range"
)]
struct Args {
    /// Path to the Git repository
    #[arg(short, long, default_value = ".")]
    repo: PathBuf,

    /// Time range in UTC (e.g., "2300-0700" means 11 PM to 7 AM UTC)
    #[arg(short, long)]
    time_range: String,

    /// Name for the new branch (will be created as an orphan branch)
    #[arg(short, long, default_value = "nudged")]
    branch: String,

    /// Source branch to read commits from
    #[arg(short, long, default_value = "HEAD")]
    source: String,
}

#[derive(Debug, Clone, Copy)]
struct TimeRange {
    start: NaiveTime,
    end: NaiveTime,
}

impl TimeRange {
    fn parse(s: &str) -> Result<Self, String> {
        let parts: Vec<&str> = s.split('-').collect();
        if parts.len() != 2 {
            return Err(format!(
                "Invalid time range format: '{}'. Expected format: HHMM-HHMM (e.g., 2300-0700)",
                s
            ));
        }

        let start = Self::parse_time(parts[0])?;
        let end = Self::parse_time(parts[1])?;

        Ok(Self { start, end })
    }

    fn parse_time(s: &str) -> Result<NaiveTime, String> {
        if s.len() != 4 {
            return Err(format!(
                "Invalid time format: '{}'. Expected HHMM (e.g., 2300)",
                s
            ));
        }

        let hour: u32 = s[0..2]
            .parse()
            .map_err(|_| format!("Invalid hour in '{}'", s))?;
        let minute: u32 = s[2..4]
            .parse()
            .map_err(|_| format!("Invalid minute in '{}'", s))?;

        NaiveTime::from_hms_opt(hour, minute, 0)
            .ok_or_else(|| format!("Invalid time: {} hours, {} minutes", hour, minute))
    }

    fn contains(&self, time: NaiveTime) -> bool {
        if self.start <= self.end {
            // Normal range (e.g., 0900-1700)
            time >= self.start && time < self.end
        } else {
            // Overnight range (e.g., 2300-0700)
            time >= self.start || time < self.end
        }
    }
}

#[derive(Debug, Clone)]
struct CommitInfo {
    hash: String,
    author_name: String,
    author_email: String,
    author_date: DateTime<FixedOffset>,
    committer_name: String,
    committer_email: String,
    committer_date: DateTime<FixedOffset>,
}

fn run_git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(["-C", repo.to_str().unwrap()])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed to run git command: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Git command failed: {}", stderr));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn run_git_with_env(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.args(["-C", repo.to_str().unwrap()])
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    for (key, value) in env {
        cmd.env(key, value);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run git command: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("Git command failed: {}", stderr));
    }

    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn get_commits(repo: &Path, source: &str) -> Result<Vec<CommitInfo>, String> {
    // Get commits in chronological order (oldest first)
    let format = "%H%n%an%n%ae%n%aI%n%cn%n%ce%n%cI%n---";
    let output = run_git(
        repo,
        &["log", "--reverse", &format!("--format={}", format), source],
    )?;

    if output.is_empty() {
        return Ok(Vec::new());
    }

    let mut commits = Vec::new();
    let entries: Vec<&str> = output.split("---\n").collect();

    for entry in entries {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }

        let lines: Vec<&str> = entry.lines().collect();
        if lines.len() < 7 {
            continue;
        }

        let author_date = DateTime::parse_from_rfc3339(lines[3])
            .map_err(|e| format!("Failed to parse author date '{}': {}", lines[3], e))?;
        let committer_date = DateTime::parse_from_rfc3339(lines[6])
            .map_err(|e| format!("Failed to parse committer date '{}': {}", lines[6], e))?;

        commits.push(CommitInfo {
            hash: lines[0].to_string(),
            author_name: lines[1].to_string(),
            author_email: lines[2].to_string(),
            author_date,
            committer_name: lines[4].to_string(),
            committer_email: lines[5].to_string(),
            committer_date,
        });
    }

    Ok(commits)
}

fn is_timestamp_compliant(dt: &DateTime<FixedOffset>, range: &TimeRange) -> bool {
    let utc_time = dt.naive_utc().time();
    range.contains(utc_time)
}

fn nudge_to_compliance(
    dt: DateTime<FixedOffset>,
    range: &TimeRange,
) -> (DateTime<FixedOffset>, chrono::Duration) {
    let mut current = dt;
    let mut total_nudge = chrono::Duration::zero();
    let ten_minutes = chrono::Duration::minutes(10);

    while !is_timestamp_compliant(&current, range) {
        current += ten_minutes;
        total_nudge += ten_minutes;
    }

    (current, total_nudge)
}

fn format_git_date(dt: &DateTime<FixedOffset>) -> String {
    dt.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

fn process_commits(
    repo: &Path,
    commits: &[CommitInfo],
    range: &TimeRange,
    branch: &str,
) -> Result<(), String> {
    if commits.is_empty() {
        println!("No commits to process.");
        return Ok(());
    }

    // Create orphan branch
    run_git(repo, &["checkout", "--orphan", branch])?;

    // Remove all files from the index (but keep them in working directory)
    let _ = run_git(repo, &["rm", "-rf", "--cached", "."]);

    // Reset to clean state
    let _ = run_git(repo, &["clean", "-fd"]);

    let mut accumulated_nudge = chrono::Duration::zero();

    for (i, commit) in commits.iter().enumerate() {
        println!(
            "Processing commit {}/{}: {}",
            i + 1,
            commits.len(),
            &commit.hash[..8.min(commit.hash.len())]
        );

        // Step 1: Apply accumulated nudge to original timestamps
        let mut author_date = commit.author_date + accumulated_nudge;
        let mut committer_date = commit.committer_date + accumulated_nudge;
        let mut author_name = commit.author_name.clone();
        let mut author_email = commit.author_email.clone();

        // Step 2: Check if both timestamps are compliant
        let author_compliant = is_timestamp_compliant(&author_date, range);
        let committer_compliant = is_timestamp_compliant(&committer_date, range);

        if !author_compliant || !committer_compliant {
            // Step 3: Align author to committer
            author_date = committer_date;
            author_name.clone_from(&commit.committer_name);
            author_email.clone_from(&commit.committer_email);

            // Check again
            if !is_timestamp_compliant(&committer_date, range) {
                // Step 4: Nudge until compliant
                let (new_date, nudge) = nudge_to_compliance(committer_date, range);
                author_date = new_date;
                committer_date = new_date;
                accumulated_nudge += nudge;
            }
        }

        // Cherry-pick the commit
        let cherry_result = run_git(repo, &["cherry-pick", "-n", &commit.hash]);
        if cherry_result.is_err() {
            // If cherry-pick fails, try to continue with empty commit or skip
            println!(
                "Warning: Cherry-pick failed for {}, attempting to continue...",
                &commit.hash[..8.min(commit.hash.len())]
            );
            let _ = run_git(repo, &["cherry-pick", "--abort"]);

            // Try cherry-pick with allow-empty
            let result = run_git(repo, &["cherry-pick", "-n", "--allow-empty", &commit.hash]);
            if result.is_err() {
                println!(
                    "Skipping commit {} due to conflicts",
                    &commit.hash[..8.min(commit.hash.len())]
                );
                continue;
            }
        }

        // Get the original commit message
        let message = run_git(repo, &["log", "-1", "--format=%B", &commit.hash])?;

        // Commit with adjusted timestamps
        let author_date_str = format_git_date(&author_date);
        let committer_date_str = format_git_date(&committer_date);

        let env = [
            ("GIT_AUTHOR_NAME", author_name.as_str()),
            ("GIT_AUTHOR_EMAIL", author_email.as_str()),
            ("GIT_AUTHOR_DATE", author_date_str.as_str()),
            ("GIT_COMMITTER_NAME", commit.committer_name.as_str()),
            ("GIT_COMMITTER_EMAIL", commit.committer_email.as_str()),
            ("GIT_COMMITTER_DATE", committer_date_str.as_str()),
        ];

        run_git_with_env(repo, &["commit", "--allow-empty", "-m", &message], &env)?;

        println!(
            "  Author:    {} -> {}",
            commit.author_date.format("%Y-%m-%d %H:%M:%S %z"),
            author_date.format("%Y-%m-%d %H:%M:%S %z")
        );
        println!(
            "  Committer: {} -> {}",
            commit.committer_date.format("%Y-%m-%d %H:%M:%S %z"),
            committer_date.format("%Y-%m-%d %H:%M:%S %z")
        );
    }

    println!(
        "\nDone! Created branch '{}' with {} commits.",
        branch,
        commits.len()
    );
    println!(
        "Total accumulated nudge: {} minutes",
        accumulated_nudge.num_minutes()
    );

    Ok(())
}

fn main() -> Result<(), String> {
    let args = Args::parse();

    // Validate repository path
    if !args.repo.exists() {
        return Err(format!("Repository path does not exist: {:?}", args.repo));
    }

    let git_dir = args.repo.join(".git");
    if !git_dir.exists() {
        return Err(format!("Not a git repository: {:?}", args.repo));
    }

    // Parse time range
    let range = TimeRange::parse(&args.time_range)?;
    println!(
        "Time range (UTC): {:02}:{:02} - {:02}:{:02}",
        range.start.hour(),
        range.start.minute(),
        range.end.hour(),
        range.end.minute()
    );

    // Get commits from source branch
    println!("Reading commits from '{}'...", args.source);
    let commits = get_commits(&args.repo, &args.source)?;
    println!("Found {} commits to process.", commits.len());

    // Process commits
    process_commits(&args.repo, &commits, &range, &args.branch)?;

    Ok(())
}
