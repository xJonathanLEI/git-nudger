# git-nudger

`git-nudger` is a simple command line utility for "cleaning up" a Git repository in a way such that all commits only ever fall into a certain time range. Cleaning up repositories this way avoids leaking important personal information as commit timestamps can usually reveal important hints for geolocation.

## How it works

The user would first specify a repository to be worked on, as well as a time range in UTC that commits must fall into (e.g. `2300-0700`).

The tool then works by creating a new orphaned branch and "cherry-picking" all commits in chronological order.

For each commit picked, it resets to the point before the commit (usually `HEAD^`), then it calculates the new commit time and author time:

1. Adjust the **original** commit and author timestamps by adding the accumulated nudge (explained later) so far
2. Check if both timestamps fall into the time range when converted to UTC
   - If they both do, these are now the final timestamps; otherwise
   - align the author to the committer so they're now both equal (including time, name, and email). Now see if the new timestamp is compliant. If so they're now final; otherwise
   - increase this timestamp by 10-minute "nudges" until it falls in range. This now-compliant timstamp is final. Add the nudges necessary to the accumulated nudge.

Once the tool has the final new timestamps, it uses this information to stage and commit the changes by injecting `GIT_AUTHOR_XXX` and `GIT_COMMITTER_XXX` environment variables for the `git commit` command.

This process continues until the new branch contains all the commits found in the original branch.

Note that the tool retains original timezone information (except when replacing author with committer) even though the time range comparison is done via UTC.

Timetstamps are always only **nudged** into the future to avoid exposing the fact that such timestamp adjustment process has ever happened. If an alternative approach were used where timestamps can be modified to be earlier in time, certain commits could become "impossible" for using information (e.g. dependency versions) not yet available at the time.
