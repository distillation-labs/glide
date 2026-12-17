#!/usr/bin/env zsh

setopt no_unset

zle() {}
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
