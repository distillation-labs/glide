#!/usr/bin/env zsh

setopt no_unset

typeset -g BUFFER=""
typeset -gi CURSOR=0
typeset -g GLIDE_TEST_ZLE_WIDGET=""
typeset -g GLIDE_TEST_ZLE_MESSAGE=""

zle() {
  case "$1" in
    -M) GLIDE_TEST_ZLE_MESSAGE="${2:-}" ;;
    -N) return 0 ;;
    *) GLIDE_TEST_ZLE_WIDGET="$1" ;;
  esac
}
bindkey() {}

root="${0:A:h:h}"
source "$root/share/glide.zsh"

fail() {
  print -u2 -- "FAIL: $1"
  exit 1
}

assert_equal() {
  [[ "$1" == "$2" ]] || fail "$3"
}

assert_parse_succeeds() {
  _glide_parse_output "$1" "$2" || fail "$3"
}

assert_parse_fails_without_changing_buffer() {
  local output="$1"
  local original_buffer="$2"
  BUFFER="$original_buffer"
  if _glide_parse_output "$output" "$original_buffer"; then
    fail "$3"
  fi
  assert_equal "$BUFFER" "$original_buffer" "$3 changed BUFFER"
  assert_equal "$_GLIDE_HAS_CORRECTION" 0 "$3 set correction state"
}

encode_text() {
  printf '%s' "$1" | base64 | tr -d '\n'
}

empty_output_is_no_correction() {
  BUFFER="unchanged"
  assert_parse_succeeds "" "$BUFFER" "empty output"
  assert_equal "$_GLIDE_HAS_CORRECTION" 0 "empty output correction state"
  assert_equal "$_GLIDE_DECODED_BUFFER" "" "empty output decoded text"
}

valid_record_round_trip() {
  local original_buffer="éx"
  local expected="éy"
  local payload
  payload="$(encode_text "$expected")"
  BUFFER="$original_buffer"

  assert_parse_succeeds \
    "MESSAGE x y 2 3"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    "$original_buffer" "valid record"
  assert_equal "$_GLIDE_DECODED_BUFFER" "$expected" "valid record decoded text"
  assert_equal "$_GLIDE_HAS_CORRECTION" 1 "valid record correction state"
  assert_equal "$GLIDE_LAST_HINT" "x -> y" "valid record hint"
}

trailing_newline_round_trip() {
  local expected=$'the\n'
  local payload
  payload="$(encode_text "$expected")"

  assert_parse_succeeds \
    "MESSAGE teh the 0 3"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    $'teh\n' "trailing newline"
  assert_equal "$_GLIDE_DECODED_BUFFER" "$expected" "trailing newline was not preserved"
}

multiline_round_trip() {
  local expected=$'the\nnext'
  local payload
  payload="$(encode_text "$expected")"

  assert_parse_succeeds \
    "MESSAGE teh the 0 3"$'\n'"MESSAGE nxt next 4 7"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    $'teh\nnxt' "multiline"
  assert_equal "$_GLIDE_DECODED_BUFFER" "$expected" "multiline text was not preserved"
}

reject_empty_apply64() {
  assert_parse_fails_without_changing_buffer \
    $'MESSAGE teh the 0 3\nAPPLY display-only\nAPPLY64 ' "teh" "empty APPLY64"
}

reject_mismatched_apply64() {
  local payload
  payload="$(encode_text "evil")"

  assert_parse_fails_without_changing_buffer \
    "MESSAGE teh the 0 3"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    "teh" "mismatched APPLY64"
  assert_parse_fails_without_changing_buffer \
    $'MESSAGE teh the 0 3\nAPPLY display-only\nAPPLY64 dGhlAA==\n' \
    "teh" "APPLY64 with embedded NUL"
}

reject_blank_only_output() {
  assert_parse_fails_without_changing_buffer $' \n\t\n' "teh" "blank-only output"
  [[ -n "$GLIDE_LAST_ERROR" ]] || fail "blank-only output was not reported"
}

reject_duplicate_and_unknown_records() {
  assert_parse_fails_without_changing_buffer \
    $'MESSAGE teh the 0 3\nAPPLY display-only\nAPPLY64 dGhl\nAPPLY64 dGhl\n' \
    "teh" "duplicate APPLY64"
  assert_parse_fails_without_changing_buffer \
    $'UNKNOWN record\n' "teh" "unknown record"
}

reject_malformed_offsets() {
  local payload
  payload="$(encode_text "the")"
  assert_parse_fails_without_changing_buffer \
    "MESSAGE teh the 1 4"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    "teh" "out-of-range offsets"
  assert_parse_fails_without_changing_buffer \
    "MESSAGE eh e 0 2"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    "teh" "mismatched original range"
  assert_parse_fails_without_changing_buffer \
    "MESSAGE teh the 0 3"$'\n'"MESSAGE eh e 1 3"$'\n'"APPLY display-only"$'\n'"APPLY64 $payload"$'\n' \
    "teh" "overlapping offsets"

}


assert_tab_falls_through() {
  local buffer="$1"
  local cursor="$2"
  local output="$3"
  local expected_call="${4:-yes}"
  local suggest_count_before
  local complete_count_before

  suggest_count_before="$(wc -c < "$GLIDE_TEST_SUGGEST_COUNT" | tr -d ' ')"
  complete_count_before="$(wc -c < "$GLIDE_TEST_COMPLETE_COUNT" | tr -d ' ')"
  GLIDE_TEST_CHECK_OUTPUT=""
  GLIDE_TEST_COMPLETION="$output"
  BUFFER="$buffer"
  CURSOR="$cursor"
  _GLIDE_CACHE_VALID=0
  _GLIDE_COMPLETION_CACHE_VALID=0
  _GLIDE_SUGGEST_CACHE_VALID=0
  GLIDE_TEST_ZLE_WIDGET=""
  _glide_tab || fail "Tab fallback returned failure for $buffer"
  assert_equal "$BUFFER" "$buffer" "invalid completion changed BUFFER"
  assert_equal "$GLIDE_TEST_ZLE_WIDGET" "expand-or-complete" "invalid completion skipped shell fallback"
  if (( cursor == ${#buffer} )); then
    assert_equal "$(wc -c < "$GLIDE_TEST_SUGGEST_COUNT" | tr -d ' ')" "$((suggest_count_before + 1))" \
      "end-of-buffer Tab did not invoke suggest exactly once"
  elif [[ "$expected_call" == "yes" ]]; then
    assert_equal "$(wc -c < "$GLIDE_TEST_COMPLETE_COUNT" | tr -d ' ')" "$((complete_count_before + 1))" \
      "mid-buffer completion command was not invoked"
  else
    assert_equal "$(wc -c < "$GLIDE_TEST_COMPLETE_COUNT" | tr -d ' ')" "$complete_count_before" \
      "completion command ran without an eligible prefix"
  fi
}

tab_suggest_validates_protocol_and_falls_back() {
  local temp_dir="${TMPDIR:-/tmp}/glide-zsh-suggest.$$"
  local glide_stub="$temp_dir/glide"
  local completion_count="$temp_dir/completion-count"
  local suggest_count="$temp_dir/suggest-count"
  local suggest_text="$temp_dir/suggest-text"
  local completion_context="$temp_dir/completion-context"
  local completion_context_flag="$temp_dir/completion-context-flag"
  local no_result_count_before
  local no_result_count_after
  mkdir -p "$temp_dir"
  cat > "$glide_stub" <<'EOF'
#!/bin/sh
case "$1" in
  check) printf '%s' "${GLIDE_TEST_CHECK_OUTPUT:-}" ;;
  suggest)
    printf x >> "$GLIDE_TEST_SUGGEST_COUNT"
    printf '%s' "$3" > "$GLIDE_TEST_SUGGEST_TEXT"
    if [ -n "${GLIDE_TEST_CHECK_OUTPUT:-}" ]; then
      printf '%s' "$GLIDE_TEST_CHECK_OUTPUT"
    else
      printf '%s' "${GLIDE_TEST_COMPLETION:-}"
    fi
    ;;
  complete)
    printf x >> "$GLIDE_TEST_COMPLETE_COUNT"
    printf '%s' "$4" > "$GLIDE_TEST_CONTEXT_FLAG"
    printf '%s' "$5" > "$GLIDE_TEST_CONTEXT"
    printf '%s' "${GLIDE_TEST_COMPLETION:-}"
    ;;
esac
EOF
  chmod +x "$glide_stub"
  GLIDE_BIN="$glide_stub"
  GLIDE_TEST_COMPLETE_COUNT="$completion_count"
  GLIDE_TEST_SUGGEST_COUNT="$suggest_count"
  GLIDE_TEST_SUGGEST_TEXT="$suggest_text"
  GLIDE_TEST_CONTEXT="$completion_context"
  GLIDE_TEST_CONTEXT_FLAG="$completion_context_flag"
  GLIDE_TEST_CHECK_OUTPUT=""
  GLIDE_TEST_COMPLETION=$'COMPLETION hello\n'
  export GLIDE_TEST_COMPLETE_COUNT GLIDE_TEST_SUGGEST_COUNT GLIDE_TEST_SUGGEST_TEXT
  export GLIDE_TEST_CONTEXT GLIDE_TEST_CONTEXT_FLAG GLIDE_TEST_CHECK_OUTPUT GLIDE_TEST_COMPLETION

  _GLIDE_COMPLETION_CACHE_VALID=0
  _GLIDE_CACHE_VALID=0
  _GLIDE_SUGGEST_CACHE_VALID=0
  BUFFER="words hel"
  CURSOR=${#BUFFER}
  GLIDE_TEST_ZLE_WIDGET=""
  _glide_tab || fail "valid word completion returned failure"
  assert_equal "$BUFFER" "words hello" "valid suggestion was not applied"
  assert_equal "$CURSOR" "11" "valid suggestion cursor position"
  assert_equal "$GLIDE_TEST_ZLE_WIDGET" "redisplay" "valid suggestion did not redisplay"
  assert_equal "$(wc -c < "$suggest_count" | tr -d ' ')" "1" "end-of-buffer Tab did not invoke suggest once"
  assert_equal "$(<"$suggest_text")" "words hel" "suggest did not receive the full buffer"

  _GLIDE_CACHE_VALID=0
  BUFFER=$'words hel\nnext'
  CURSOR=9
  GLIDE_TEST_ZLE_WIDGET=""
  _glide_tab || fail "valid completion before a later line returned failure"
  assert_equal "$BUFFER" $'words hello\nnext' "completion changed text after the current line"
  assert_equal "$CURSOR" "11" "mid-buffer completion cursor position"
  assert_equal "$(<"$completion_context_flag")" "--context" "mid-buffer context option was not passed"
  assert_equal "$(<"$completion_context")" "words " "mid-buffer context was not passed"

  _GLIDE_SUGGEST_CACHE_VALID=0
  GLIDE_TEST_CHECK_OUTPUT=$'MESSAGE teh the 0 3\nAPPLY display-only\nAPPLY64 dGhl\n'
  GLIDE_TEST_COMPLETION=$'COMPLETION totally\n'
  BUFFER="teh"
  CURSOR=3
  GLIDE_TEST_ZLE_WIDGET=""
  no_result_count_before="$(wc -c < "$suggest_count" | tr -d ' ')"
  _glide_tab || fail "typo correction returned failure"
  assert_equal "$BUFFER" "the" "completion took priority over typo correction"
  assert_equal "$(wc -c < "$suggest_count" | tr -d ' ')" "$((no_result_count_before + 1))" \
    "correction Tab did not invoke suggest once"

  GLIDE_TEST_CHECK_OUTPUT=""
  assert_tab_falls_through "hel" 3 ""
  assert_tab_falls_through "hel" 3 $'COMPLETION nope\n'
  assert_tab_falls_through "hel" 3 $'COMPLETION hello\nCOMPLETION help\n'
  assert_tab_falls_through "hel" 3 "COMPLETION hello"
  assert_tab_falls_through "hello world" 1 $'COMPLETION hello\n' no
  assert_tab_falls_through "hel tail" 3 $'COMPLETION hello\n' no
  assert_tab_falls_through "part_hel" 8 $'COMPLETION part_hello\n' no

  GLIDE_TEST_COMPLETION=""
  BUFFER="cache hel"
  CURSOR=${#BUFFER}
  _GLIDE_SUGGEST_CACHE_VALID=0
  _GLIDE_CACHE_VALID=0
  no_result_count_before="$(wc -c < "$suggest_count" | tr -d ' ')"
  GLIDE_TEST_ZLE_WIDGET=""
  _glide_tab || fail "first no-result suggestion failed"
  no_result_count_after="$(wc -c < "$suggest_count" | tr -d ' ')"
  assert_equal "$no_result_count_after" "$((no_result_count_before + 1))" \
    "first no-result suggestion was not invoked"

  _GLIDE_CACHE_VALID=0
  GLIDE_TEST_COMPLETION=$'COMPLETION hello\n'
  GLIDE_TEST_ZLE_WIDGET=""
  _glide_tab || fail "cached no-result suggestion failed"
  assert_equal "$(wc -c < "$suggest_count" | tr -d ' ')" "$no_result_count_after" \
    "repeated query invoked suggest again"
  assert_equal "$BUFFER" "cache hel" "cached no-result changed BUFFER"
  assert_equal "$GLIDE_TEST_ZLE_WIDGET" "expand-or-complete" "cached no-result skipped fallback"

  GLIDE_TEST_CHECK_OUTPUT=$'MESSAGE teh the 0 3\nAPPLY display-only\nAPPLY64 dGhl\n'
  BUFFER="bad"
  CURSOR=${#BUFFER}
  _GLIDE_SUGGEST_CACHE_VALID=0
  GLIDE_TEST_CHECK_OUTPUT=$'MESSAGE bad good 0 3\nAPPLY display-only\nAPPLY64 dGhl\n'
  GLIDE_TEST_ZLE_WIDGET=""
  if _glide_tab; then
    fail "malformed correction suggestion was accepted"
  fi
  assert_equal "$BUFFER" "bad" "malformed correction changed BUFFER"
  assert_equal "$_GLIDE_HAS_CORRECTION" "0" "malformed correction set correction state"

  rm -rf "$temp_dir"
}

tab_suggest_validates_protocol_and_falls_back
empty_output_is_no_correction
valid_record_round_trip
trailing_newline_round_trip
multiline_round_trip
reject_empty_apply64
reject_mismatched_apply64
reject_blank_only_output
reject_duplicate_and_unknown_records
reject_malformed_offsets

exact_repeated_buffer_is_cached() {
  local temp_dir="${TMPDIR:-/tmp}/glide-zsh-cache.$$"
  local first_stub="$temp_dir/first"
  local second_stub="$temp_dir/second"
  local first_count="$temp_dir/first-count"
  local second_count="$temp_dir/second-count"

  mkdir -p "$temp_dir"
  cat > "$first_stub" <<EOF
#!/bin/sh
printf x >> '$first_count'
exit 0
EOF
  cat > "$second_stub" <<EOF
#!/bin/sh
printf x >> '$second_count'
exit 0
EOF
  chmod +x "$first_stub" "$second_stub"

  GLIDE_BIN="$first_stub"
  _glide_run_check "same buffer" || fail "first cached check"
  _glide_run_check "same buffer" || fail "repeated cached check"
  assert_equal "$(wc -c < "$first_count" | tr -d ' ')" "1" \
    "repeated buffer invoked Glide more than once"

  _glide_run_check "changed buffer" || fail "changed buffer check"
  assert_equal "$(wc -c < "$first_count" | tr -d ' ')" "2" \
    "changed buffer reused the prior result"

  GLIDE_BIN="$second_stub"
  _glide_run_check "changed buffer" || fail "changed binary check"
  assert_equal "$(wc -c < "$second_count" | tr -d ' ')" "1" \
    "changed binary reused the prior result"
  rm -rf "$temp_dir"
}

exact_repeated_buffer_is_cached
print -- "zsh protocol tests passed"
