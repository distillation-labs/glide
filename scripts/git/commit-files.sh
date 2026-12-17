#!/usr/bin/env bash
# Commit pending worktree changes one file at a time.
#
# Usage: scripts/git/commit-files.sh [--message <path>=<description> ...] [--path <file> ...] [--type <commit-type>] [--co-author '<Name <email>>'] [--dry-run] [<file> ...]
#
# Options:
#   --message <mapping>   Optional per-file description override; repeat as needed.
#   --path <file>         Limit commits to the listed paths. Repeat as needed.
#   --type <commit-type>  Conventional commit type. Defaults to "chore".
#   --co-author <ident>   Co-author for the "Co-authored-by:" trailer, as "Name <email>".
#                         Falls back to $COMMIT_COAUTHOR, then to the Copilot default.
#   --dry-run             Print the commit plan without committing.

set -euo pipefail
unset COMMIT_FILE_BY_FILE_PRECHECKED

RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
NC='\033[0m'

die() { echo -e "${RED}FATAL:${NC} $*" >&2; exit 1; }
info() { echo -e "${GREEN}OK:${NC} $*"; }
warn() { echo -e "${YELLOW}WARN:${NC} $*"; }
plan() { echo -e "PLAN:${NC} $*"; }

commit_scope() {
  case "$1" in
    .agents/*) echo "agents" ;;
    .github/*) echo "ci" ;;
    AGENTS.md) echo "agents" ;;
    scripts/*) echo "git" ;;
    */*) echo "${1%%/*}" ;;
    *) echo "repo" ;;
  esac
}

VALID_TYPES="feat|fix|refactor|chore|docs|test|ci|perf|style|build|revert"
COMMIT_TYPE="chore"
DEFAULT_COAUTHOR="Copilot <223556219+Copilot@users.noreply.github.com>"
COAUTHOR="${COMMIT_COAUTHOR:-$DEFAULT_COAUTHOR}"
message_paths=()
message_descriptions=()
selected_paths=()
DRY_RUN=false

while [[ $# -gt 0 ]]; do
  case "$1" in
    --type)
      [[ $# -ge 2 ]] || die "Missing value after --type"
      COMMIT_TYPE="$2"
      [[ "$COMMIT_TYPE" =~ ^($VALID_TYPES)$ ]] || die "Invalid commit type: $COMMIT_TYPE. Valid: $VALID_TYPES"
      shift 2
      ;;
    --message)
      [[ $# -ge 2 ]] || die "Missing value after --message"
      mapping="$2"
      [[ "$mapping" == *=* ]] || die "--message must use path=description"
      message_path="${mapping%%=*}"
      message_description="${mapping#*=}"
      [[ -n "$message_path" ]] || die "--message path cannot be blank"
      [[ "$message_description" != *$'\n'* ]] || die "Commit description must be one line"
      [[ "$message_description" != *$'\r'* ]] || die "Commit description must not contain carriage returns"
      [[ "$message_description" =~ [^[:space:]] ]] || die "Commit description cannot be blank"
      [[ "$message_description" != [[:space:]]* && "$message_description" != *[[:space:]] ]] || die "Commit description cannot start or end with whitespace"
      if [[ ${#message_paths[@]} -gt 0 ]]; then
        for existing_path in "${message_paths[@]}"; do
          [[ "$existing_path" != "$message_path" ]] || die "Duplicate --message path: $message_path"
        done
      fi
      message_paths+=("$message_path")
      message_descriptions+=("$message_description")
      shift 2
      ;;
    --co-author)
      [[ $# -ge 2 ]] || die "Missing value after --co-author"
      COAUTHOR="$2"
      shift 2
      ;;
    --path)
      [[ $# -ge 2 ]] || die "Missing value after --path"
      selected_paths+=("$2")
      shift 2
      ;;
    --dry-run)
      DRY_RUN=true
      shift
      ;;
    --)
      shift
      while [[ $# -gt 0 ]]; do
        selected_paths+=("$1")
        shift
      done
      ;;
    --help)
      echo "Usage: $0 [--message <mapping> ...] [--path <file> ...] [--type <type>] [--co-author '<Name <email>>'] [--dry-run] [<file> ...]"
      echo "  --message <mapping>  Optional per-file description override"
      echo "  --path <file>       Limit commits to the listed paths"
      echo "  --type <type>     Commit type (default: chore)"
      echo "  --co-author <id>  Co-authored-by trailer as 'Name <email>' (default: \$COMMIT_COAUTHOR, else Copilot)"
      echo "  --dry-run         Show the plan without committing"
      echo "  <file>            Also limits commits to the listed paths"
      exit 0
      ;;
    *)
      [[ "$1" != -* ]] || die "Unknown argument: $1"
      selected_paths+=("$1")
      shift
      ;;
  esac
done

coauthor_pattern='^[^<>[:space:]][^<>]* <[^<>[:space:]]+@[^<>[:space:]]+>$'
[[ "$COAUTHOR" != *$'\n'* && "$COAUTHOR" =~ $coauthor_pattern ]] || die "Co-author must look like 'Name <email>': $COAUTHOR"
COAUTHOR_TRAILER="Co-authored-by: $COAUTHOR"

repo_root=$(git rev-parse --show-toplevel 2>/dev/null) || die "Not inside a Git repository"
cd "$repo_root" || die "Could not enter repository root: $repo_root"

files=()
actions=()
while IFS= read -r -d '' status; do
  code="${status:0:2}"
  file="${status:3}"

  case "$code" in
    U*|*U|AA|DD)
      die "Unmerged changes are not supported: $file"
      ;;
    *)
      files+=("$file")
      case "$code" in
        *D*|D*) actions+=("remove") ;;
        *A*|A*|\?\?) actions+=("add") ;;
        *) actions+=("update") ;;
      esac
      ;;
  esac
done < <(git status --porcelain=v1 -z --untracked-files=all --no-renames)

if [[ ${#selected_paths[@]} -gt 0 ]]; then
  filtered_files=()
  filtered_actions=()
  for index in "${!files[@]}"; do
    for selected_path in "${selected_paths[@]}"; do
      if [[ "${files[$index]}" == "$selected_path" ]]; then
        filtered_files+=("${files[$index]}")
        filtered_actions+=("${actions[$index]}")
        break
      fi
    done
  done
  if [[ ${#filtered_files[@]} -gt 0 ]]; then
    files=("${filtered_files[@]}")
    actions=("${filtered_actions[@]}")
  else
    files=()
    actions=()
  fi
fi

if [[ ${#files[@]} -eq 0 ]]; then
  info "No pending worktree changes to commit."
  exit 0
fi


info "Planned ${#files[@]} commit(s) using type \"$COMMIT_TYPE\""

if [[ ${#message_paths[@]} -gt 0 ]]; then
  for message_path in "${message_paths[@]}"; do
    message_path_found=false
    for file in "${files[@]}"; do
      if [[ "$file" == "$message_path" ]]; then
        message_path_found=true
        break
      fi
    done
    [[ "$message_path_found" == "true" ]] || warn "Ignoring --message for non-pending file: $message_path"
  done
fi

prechecked_hook=false
if [[ "$DRY_RUN" != "true" ]]; then
  add_paths=()
  remove_paths=()
  for index in "${!files[@]}"; do
    file="${files[$index]}"
    action="${actions[$index]}"
    if [[ "$action" == "remove" ]]; then
      remove_paths+=(":(literal)$file")
    else
      add_paths+=(":(literal)$file")
    fi
  done

  [[ ${#remove_paths[@]} -eq 0 ]] || git rm --cached -q --ignore-unmatch -- "${remove_paths[@]}" || die "Could not stage removals for pre-commit checks"
  [[ ${#add_paths[@]} -eq 0 ]] || git add -A -- "${add_paths[@]}" || die "Could not stage pending paths for pre-commit checks"

  pre_commit_hook="$repo_root/.husky/pre-commit"
  if [[ -f "$pre_commit_hook" ]]; then
    info "Running pre-commit checks once for ${#files[@]} file(s)"
    if ! sh "$pre_commit_hook"; then
      die "Pre-commit checks failed; no commits were created and changes remain staged"
    fi
    prechecked_hook=true
  fi
fi

for index in "${!files[@]}"; do
  file="${files[$index]}"
  action="${actions[$index]}"
  description_index=-1
  if [[ ${#message_paths[@]} -gt 0 ]]; then
    for message_index in "${!message_paths[@]}"; do
      if [[ "${message_paths[$message_index]}" == "$file" ]]; then
        description_index="$message_index"
        break
      fi
    done
  fi
  description="update ${file##*/}"
  if [[ "$description_index" -ge 0 ]]; then
    description="${message_descriptions[$description_index]}"
  fi
  scope=$(commit_scope "$file")
  commit_msg="$COMMIT_TYPE($scope): $description [$action $file]"

  echo ""
  plan "File: $file"
  plan "Message: $commit_msg"
  plan "Trailer: $COAUTHOR_TRAILER"

  if [[ "$DRY_RUN" == "true" ]]; then
    continue
  fi

  literal_path=":(literal)$file"
  if ! git diff --quiet -- "$literal_path"; then
    die "$file changed after pre-commit checks; rerun the script to lint the updated content"
  fi
  previous_commit=$(git rev-parse --verify HEAD 2>/dev/null || true)
  if [[ "$action" == "remove" && -e "$file" ]]; then
    staged_count=0
    staged_file=""
    while IFS= read -r -d '' staged_candidate; do
      staged_count=$((staged_count + 1))
      staged_file="$staged_candidate"
    done < <(git diff --cached --name-only -z)
    [[ "$staged_count" -eq 1 && "$staged_file" == "$file" ]] || die "Cannot commit ignored deletion for $file while other paths are staged"
    if [[ "$prechecked_hook" == "true" ]]; then
      if ! COMMIT_FILE_BY_FILE_PRECHECKED=1 git commit -m "$commit_msg" -m "$COAUTHOR_TRAILER"; then
        die "Commit failed for $file; worktree and index changes were preserved"
      fi
    elif ! git commit -m "$commit_msg" -m "$COAUTHOR_TRAILER"; then
      die "Commit failed for $file; worktree and index changes were preserved"
    fi
  elif [[ "$prechecked_hook" == "true" ]]; then
    if ! COMMIT_FILE_BY_FILE_PRECHECKED=1 git commit --only -m "$commit_msg" -m "$COAUTHOR_TRAILER" -- "$literal_path"; then
      die "Commit failed for $file; worktree and index changes were preserved"
    fi
  elif ! git commit --only -m "$commit_msg" -m "$COAUTHOR_TRAILER" -- "$literal_path"; then
    die "Commit failed for $file; worktree and index changes were preserved"
  fi
  committed_files=()
  while IFS= read -r -d '' committed_file; do
    committed_files+=("$committed_file")
  done < <(git diff-tree --root --no-commit-id --no-renames --name-only -r -z HEAD)
  [[ ${#committed_files[@]} -eq 1 && "${committed_files[0]}" == "$file" ]] || {
    die "Commit ${previous_commit:-<unborn>}..HEAD contains unexpected files; inspect HEAD before continuing"
  }
done

if [[ "$DRY_RUN" == "true" ]]; then
  echo ""
  warn "Dry run complete. No commits created."
else
  echo ""
  info "File-by-file commit flow complete."
fi
