#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ceearrbee <hello@breve.im>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Pattern counts over src/, production code apart from test code.
# Usage: audit-telemetry.sh [--counts | --look] [SRC_DIR]
#   --counts  one "metric<TAB>count" line per metric, production code only (for just ratchet)
#   --look    naming and comment counts, with the test-name word histogram
set -euo pipefail

mode=report
case "${1:-}" in
    --counts) mode=counts; shift ;;
    --look) mode=look; shift ;;
esac
SRC_DIR="${1:-src}"
command -v rg >/dev/null || { echo "ripgrep (rg) required" >&2; exit 1; }
[[ -d "$SRC_DIR" ]] || { echo "'$SRC_DIR' not found" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
prod="$work/prod"
mkdir -p "$prod"

# Test files: by name, plus files that a `#[cfg(test)] mod x;` declaration pulls in.
rg -t rust --files "$SRC_DIR" | sort > "$work/all"
grep -E '(^|/)tests?(/|\.rs$)|_tests\.rs$|(^|/)test_support\.rs$|(^|/)test_users\.rs$' "$work/all" > "$work/tests" || true
{ rg -t rust -n -A1 '^\s*#\[cfg\(test\)\]' "$SRC_DIR" || true; } \
    | sed -nE 's/^(.*\.rs)-[0-9]+-[[:space:]]*(pub(\([a-z]+\))? )?mod ([a-z_0-9]+);.*/\1 \4/p' \
    | while read -r file name; do
        case "$(basename "$file")" in
            mod.rs | lib.rs | main.rs) dir=$(dirname "$file") ;;
            *) dir="${file%.rs}" ;;
        esac
        [[ -f "$dir/$name.rs" ]] && echo "$dir/$name.rs"
        [[ -d "$dir/$name" ]] && rg -t rust --files "$dir/$name"
        true
    done >> "$work/tests"
sort -u "$work/tests" -o "$work/tests"
comm -23 "$work/all" "$work/tests" > "$work/prodlist"

# Copy production files, dropping inline `#[cfg(test)]` items: a `mod x {` block runs to the end
# of the file (the convention here), any other item is the next line.
while read -r f; do
    mkdir -p "$prod/$(dirname "$f")"
    awk '
        skip_rest { next }
        /^[[:space:]]*#\[cfg\(test\)\]/ { pending = 1; next }
        pending { pending = 0; if ($0 ~ /mod [a-z_0-9]+ *\{/) skip_rest = 1; next }
        { print }
    ' "$f" > "$prod/$f"
done < "$work/prodlist"

count() { # pattern dir [glob]
    local glob=()
    [[ -n "${3:-}" ]] && glob=(-g "$3")
    (cd "$2" && rg -t rust --count-matches ${glob[@]+"${glob[@]}"} "$1" . 2>/dev/null || true) \
        | awk -F: '{s += $NF} END {print s + 0}'
}

# unsafe without a `// SAFETY:` comment on one of the three lines above.
unsafe_undocumented() {
    (cd "$1" && rg -t rust -n -B3 '\bunsafe\s*(\{|impl|fn)' . 2>/dev/null || true) | awk '
        /^--$/ { safe = 0; next }
        /SAFETY:/ { safe = 1 }
        /^[^:]+:[0-9]+:/ { if (!safe) n++; safe = 0 }
        END { print n + 0 }'
}

metrics=(
    "unwrap_expect|\.(unwrap|expect)\("
    "panic_family|\b(panic|unreachable|todo|unimplemented)!\("
    "strong_capture|#\[strong\]|@strong"
    "rc_refcell|Rc<RefCell<"
    "arc_mutex|Arc<(tokio::sync::)?(Mutex|RwLock)<"
    "let_underscore|let\s+_\s*="
    "dot_ok|\.ok\(\)"
    "clone|\.clone\(\)"
)
widget_dirs='{chat,roster,chat_window,room_tab,window,preferences,members,onboarding,dialogs,shell,appearance}/**'

# Test function names: the `fn` after a `#[test]`, `#[gtk::test]`, `#[async_test]` or
# `#[tokio::test(...)]` attribute.
rg -t rust --null --files "$SRC_DIR" | xargs -0 awk -v names="$work/test_names" -v by_file="$work/test_names_by_file" '
    FNR == 1 { want = 0 }
    /^[[:space:]]*#\[([a-z0-9_]+::)*(async_)?test(\(.*\))?\]/ { want = 1; next }
    want && match($0, /fn [a-z0-9_]+/) {
        print substr($0, RSTART + 3, RLENGTH - 3) > names
        print FILENAME, substr($0, RSTART + 3, RLENGTH - 3) > by_file
        want = 0
    }
'
# Production function names, one per line.
(cd "$prod" && rg -t rust -o --no-filename '\bfn [a-z0-9_]+' -r '$0' . || true) \
    | sed 's/^fn //' > "$work/fn_names"
odd_words='keeps|shows|person|address|holds|gives|answer|says|leaves|tell|tells|lands|wire'

# Counts that only go down: names and doc comments.
name_counts() {
    printf 'test_names_8_words\t%s\n' "$(awk -F_ 'NF >= 8' "$work/test_names" | wc -l)"
    printf 'test_names_article\t%s\n' "$(grep -cE '^(test_)?(a|an|the)_' "$work/test_names" || true)"
    printf 'test_names_audit_id\t%s\n' "$(grep -cE '^(test_)?[a-z][0-9]+_[0-9]+_' "$work/test_names" || true)"
    printf 'fn_names_5_words\t%s\n' "$(awk -F_ 'NF >= 5' "$work/fn_names" | wc -l)"
    printf 'fn_names_odd_vocab\t%s\n' \
        "$(grep -cE "(^|_)($odd_words)(_|\$)" "$work/fn_names" || true)"
    printf 'doc_comment_lines\t%s\n' "$(count '^\s*//[/!]' "$prod")"
}

# Writing tells over all of src/, tests included: the assert and fixture tells live in tests.
role_ids='alice|alice2|bob|carol|mod|bot|spam|admin|me|other|root'
module_docs() { # lines -> files whose leading //! header has that many lines (3 means 3 or more)
    rg -t rust -l '^//!' "$SRC_DIR" | xargs -r awk -v want="$1" '
        function done_file() { if (n == want || (want == 3 && n > 3)) m++ }
        FNR == 1 && NR > 1 { done_file() }
        FNR == 1 { n = 0; done = 0 }
        done { next }
        /^\/\/!\s*$/ || /^\/\/! \[[^]]+\]: / { next }
        /^\/\/!/ { n++; next }
        { done = 1 }
        END { done_file(); print m + 0 }'
}

tell_counts() {
    printf 'comment_because\t%s\n' "$(count '^\s*//[/!]?.*(\bbecause\b|, since\b)' "$SRC_DIR")"
    printf 'comment_semicolon\t%s\n' "$(count '^\s*//[/!]?.*; [a-z]' "$SRC_DIR")"
    printf 'module_doc_2_lines\t%s\n' "$(module_docs 2)"
    printf 'module_doc_3_lines\t%s\n' "$(module_docs 3)"
    # Tests in one file that share their last two name words, in groups of three or more.
    printf 'test_suffix_groups\t%s\n' "$(awk '
        { k = split($2, w, "_"); if (k >= 3) c[$1 " " w[k - 1] "_" w[k]]++ }
        END { for (g in c) if (c[g] >= 3) t += c[g]; print t + 0 }' "$work/test_names_by_file")"
    printf 'assert_msg_5_words\t%s\n' \
        "$(count "assert(_eq|_ne)?!\(.*, \"[a-z][a-z]*( [a-z0-9']+){4,}\"" "$SRC_DIR")"
    printf 'fixture_placeholder_ids\t%s\n' "$( (rg -t rust -o --no-filename \
        '"@[a-z0-9_]+:(example\.org|localhost)' "$SRC_DIR" || true) \
        | grep -cvE "^\"@($role_ids):" || true)"
    printf 'fixture_alphabet\t%s\n' "$(count 'AbCdEf|abcdefgh|0123456789' "$SRC_DIR")"
}

if [[ $mode == counts ]]; then
    for m in "${metrics[@]}"; do
        printf '%s\t%s\n' "${m%%|*}" "$(count "${m#*|}" "$prod")"
    done
    printf 'std_fs_in_widgets\t%s\n' "$(count 'std::fs\b' "$prod/$SRC_DIR" "$widget_dirs")"
    printf 'unsafe_undocumented\t%s\n' "$(unsafe_undocumented "$prod")"
    name_counts
    tell_counts
    exit 0
fi

if [[ $mode == look ]]; then
    name_counts
    tell_counts
    printf 'test_fns\t%s\n' "$(wc -l < "$work/test_names")"
    printf 'comment_lines\t%s\n' "$(count '^\s*//([^/!]|$)' "$prod")"
    printf 'expect_attrs\t%s\n' "$(count '#!?\[expect\(' "$prod")"
    printf 'tracing_calls\t%s\n' "$(count '\b(tracing::)?(trace|debug|info|warn|error)!\(' "$prod")"
    printf 'prod_lines\t%s\n' "$(find "$prod" -name '*.rs' -exec cat {} + | wc -l)"
    printf 'prod_files_under_40_lines\t%s\n' \
        "$(find "$prod" -name '*.rs' -exec wc -l {} + | awk '$2 != "total" && $1 < 40' | wc -l)"
    echo
    echo "# Test names by word count"
    awk -F_ '{n[NF]++} END {for (k in n) print k "\t" n[k]}' "$work/test_names" | sort -n
    echo
    echo "# Odd words in production fn names"
    grep -oE "(^|_)($odd_words)(_|\$)" "$work/fn_names" | tr -d _ | sort | uniq -c | sort -rn || true
    exit 0
fi

loc() { xargs -r cat < "$1" | wc -l | tr -d ' '; }
echo "# Telemetry (\`$SRC_DIR\`)"
echo
echo "| Metric | Production | Tests |"
echo "|---|---|---|"
echo "| Rust files | $(wc -l < "$work/prodlist") | $(wc -l < "$work/tests") |"
echo "| Lines | $(loc "$work/prodlist") | $(loc "$work/tests") |"
for m in "${metrics[@]}"; do
    p=$(count "${m#*|}" "$prod")
    a=$(count "${m#*|}" .)
    echo "| ${m%%|*} | $p | $((a - p)) |"
done
echo "| std_fs_in_widgets | $(count 'std::fs\b' "$prod/$SRC_DIR" "$widget_dirs") | |"
echo "| unsafe_undocumented | $(unsafe_undocumented "$prod") | |"
echo
echo "## Largest production files"
echo
echo "| File | Lines |"
echo "|---|---|"
xargs -r wc -l < "$work/prodlist" | grep -v ' total$' | sort -rn | head -15 \
    | awk '{printf "| `%s` | %d |\n", $2, $1}'
echo
echo "## Top production files by unwrap/expect"
echo
echo "| File | Count |"
echo "|---|---|"
(cd "$prod" && rg -t rust --count-matches '\.(unwrap|expect)\(' . || true) \
    | awk -F: '{print $2 "\t" $1}' | sort -rn | head -15 \
    | awk -F'\t' '{sub("^\\./", "", $2); printf "| `%s` | %d |\n", $2, $1}'
