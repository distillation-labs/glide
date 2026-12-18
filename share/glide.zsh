# Glide zsh integration: validates check output before suggesting or applying buffer edits.

typeset -g GLIDE_BIN="${GLIDE_BIN:-glide}"
typeset -g GLIDE_LAST_HINT=""
typeset -g GLIDE_LAST_ERROR=""
typeset -g _GLIDE_CHECK_OUTPUT=""
typeset -g _GLIDE_APPLY64=""
typeset -g _GLIDE_DECODED_BUFFER=""
typeset -g _GLIDE_HAS_CORRECTION=0
typeset -ga _GLIDE_MESSAGE_STARTS=()
typeset -ga _GLIDE_MESSAGE_ENDS=()
typeset -ga _GLIDE_MESSAGE_ORIGINALS=()
typeset -ga _GLIDE_MESSAGE_REPLACEMENTS=()
typeset -gA _GLIDE_TAB_FALLBACKS

# Keep one complete check result so repeated widget actions do not invoke Glide again.
typeset -g _GLIDE_CACHE_VALID=0
typeset -g _GLIDE_CACHE_BIN=""
typeset -g _GLIDE_CACHE_BUFFER=""
typeset -g _GLIDE_CACHE_STATUS=0
typeset -g _GLIDE_CACHE_OUTPUT=""
typeset -g _GLIDE_CACHE_APPLY64=""
typeset -g _GLIDE_CACHE_DECODED_BUFFER=""
typeset -g _GLIDE_CACHE_HAS_CORRECTION=0
typeset -g _GLIDE_CACHE_HINT=""
typeset -g _GLIDE_CACHE_ERROR=""
typeset -ga _GLIDE_CACHE_MESSAGE_STARTS=()
typeset -ga _GLIDE_CACHE_MESSAGE_ENDS=()
typeset -ga _GLIDE_CACHE_MESSAGE_ORIGINALS=()
typeset -ga _GLIDE_CACHE_MESSAGE_REPLACEMENTS=()

# Keep one context-sensitive completion result, including no-result responses.
typeset -gi _GLIDE_COMPLETION_CACHE_VALID=0
typeset -g _GLIDE_COMPLETION_CACHE_BIN=""
typeset -g _GLIDE_COMPLETION_CACHE_PREFIX=""
typeset -g _GLIDE_COMPLETION_CACHE_CONTEXT=""
typeset -g _GLIDE_COMPLETION_CACHE_OUTPUT=""

typeset -gi _GLIDE_SUGGEST_CACHE_VALID=0
typeset -g _GLIDE_SUGGEST_CACHE_BIN=""
typeset -g _GLIDE_SUGGEST_CACHE_BUFFER=""
typeset -gi _GLIDE_SUGGEST_CACHE_STATUS=0
typeset -g _GLIDE_SUGGEST_CACHE_OUTPUT=""


# Report shell-consumer errors without retaining partially parsed protocol state.
_glide_report_error() {
  _GLIDE_APPLY64=""
  _GLIDE_DECODED_BUFFER=""
  _GLIDE_HAS_CORRECTION=0
  _GLIDE_MESSAGE_STARTS=()
  _GLIDE_MESSAGE_ENDS=()
  _GLIDE_MESSAGE_ORIGINALS=()
  _GLIDE_MESSAGE_REPLACEMENTS=()
  GLIDE_LAST_ERROR="$1"
  GLIDE_LAST_HINT=""
  zle -M -- "$GLIDE_LAST_ERROR"
  return 1
}

# Decode and canonicalize the authoritative APPLY64 payload.
_glide_decode_apply64() {
  local payload="$1"
  local decoded_with_sentinel
  local reencoded_with_sentinel
  local decode_status
  local encode_status

  setopt localoptions pipefail
  if [[ "$OSTYPE" == darwin* ]]; then
    decoded_with_sentinel="$({
      /usr/bin/base64 -D <<< "$payload"
      decode_status=$?
      printf '\034'
      exit "$decode_status"
    })"
  else
    decoded_with_sentinel="$({
      command base64 -d <<< "$payload"
      decode_status=$?
      printf '\034'
      exit "$decode_status"
    })"
  fi
  decode_status=$?
  decoded_with_sentinel="${decoded_with_sentinel%$'\034'}"

  if (( decode_status != 0 )); then
    _glide_report_error "Glide protocol error: APPLY64 could not be decoded."
    return 1
  fi

  reencoded_with_sentinel="$({
    printf '%s' "$decoded_with_sentinel" | command base64 | command tr -d '\n'
    encode_status=$?
    printf '\034'
    exit "$encode_status"
  })"
  encode_status=$?
  reencoded_with_sentinel="${reencoded_with_sentinel%$'\034'}"
  if (( encode_status != 0 )); then
    _glide_report_error "Glide protocol error: APPLY64 could not be verified."
    return 1
  fi
  if [[ "$reencoded_with_sentinel" != "$payload" ]]; then
    _glide_report_error "Glide protocol error: APPLY64 contains unsupported bytes."
    return 1
  fi

  _GLIDE_DECODED_BUFFER="$decoded_with_sentinel"
}

# Compare decimal offsets without relying on shell integer overflow behavior.
_glide_offset_within_buffer() {
  local offset="$1"
  local byte_length="$2"

  [[ "$offset" == 0 || "$offset" != 0* ]] || return 1
  if (( ${#offset} < ${#byte_length} )); then
    return 0
  fi
  if (( ${#offset} > ${#byte_length} )); then
    return 1
  fi
  [[ "$offset" == "$byte_length" || "$offset" < "$byte_length" ]]
}

# Verify all MESSAGE ranges, then reconstruct and compare the corrected buffer.
_glide_validate_corrections() {
  setopt localoptions nomultibyte
  unsetopt ksharrays

  local original_buffer="$1"
  local decoded_buffer="$2"
  local corrected_buffer="$original_buffer"
  local byte_length=${#original_buffer}
  local start
  local end
  local previous_end=0
  local segment
  local prefix
  local suffix
  local corrected_length
  local -i index
  local message_count=${#_GLIDE_MESSAGE_STARTS}

  for (( index = 1; index <= message_count; index++ )); do
    start="${_GLIDE_MESSAGE_STARTS[index]}"
    end="${_GLIDE_MESSAGE_ENDS[index]}"
    if ! _glide_offset_within_buffer "$start" "$byte_length" \
      || ! _glide_offset_within_buffer "$end" "$byte_length"; then
      _glide_report_error "Glide protocol error: MESSAGE offset is outside the input buffer."
      return 1
    fi
    if (( start >= end || (index > 1 && start < previous_end) )); then
      _glide_report_error "Glide protocol error: MESSAGE offsets overlap or are out of order."
      return 1
    fi
    segment="${original_buffer[$((start + 1)),$end]}"
    if [[ "$segment" != "${_GLIDE_MESSAGE_ORIGINALS[index]}" ]]; then
      _glide_report_error "Glide protocol error: MESSAGE original does not match the input buffer."
      return 1
    fi
    previous_end="$end"
  done

  for (( index = message_count; index >= 1; index-- )); do
    start="${_GLIDE_MESSAGE_STARTS[index]}"
    end="${_GLIDE_MESSAGE_ENDS[index]}"
    prefix=""
    suffix=""
    if (( start > 0 )); then
      prefix="${corrected_buffer[1,$start]}"
    fi
    corrected_length=${#corrected_buffer}
    if (( end < corrected_length )); then
      suffix="${corrected_buffer[$((end + 1)),$corrected_length]}"
    fi
    corrected_buffer="${prefix}${_GLIDE_MESSAGE_REPLACEMENTS[index]}${suffix}"
  done

  if [[ "$corrected_buffer" != "$decoded_buffer" ]]; then
    _glide_report_error "Glide protocol error: APPLY64 does not match the MESSAGE corrections."
    return 1
  fi
  return 0
}

# Parse the complete correction protocol and populate state only after validation.
_glide_parse_output() {
  setopt localoptions nomultibyte
  unsetopt ksharrays

  local output="$1"
  local original_buffer="$2"
  local line
  local phase=0
  local message_count=0
  local apply_count=0
  local apply64_count=0
  local message_re="^MESSAGE ([A-Za-z0-9_'-]+) ([A-Za-z0-9_'-]+) ([0-9]+) ([0-9]+)$"
  local base64_re='^([A-Za-z0-9+/]{4})*([A-Za-z0-9+/][AQgw]==|[A-Za-z0-9+/]{2}[AEIMQUYcgkosw048]=)?$'
  local -a hints=()

  _GLIDE_APPLY64=""
  _GLIDE_DECODED_BUFFER=""
  _GLIDE_HAS_CORRECTION=0
  _GLIDE_MESSAGE_STARTS=()
  _GLIDE_MESSAGE_ENDS=()
  _GLIDE_MESSAGE_ORIGINALS=()
  _GLIDE_MESSAGE_REPLACEMENTS=()
  GLIDE_LAST_HINT=""
  GLIDE_LAST_ERROR=""

  [[ -z "$output" ]] && return 0

  while IFS= read -r line || [[ -n "$line" ]]; do
    case "$line" in
      "")
        continue
        ;;
      MESSAGE\ *)
        if (( phase != 0 )) || ! [[ "$line" =~ $message_re ]]; then
          _glide_report_error "Glide protocol error: malformed MESSAGE record."
          return 1
        fi
        hints+=("${match[1]} -> ${match[2]}")
        _GLIDE_MESSAGE_ORIGINALS+=("${match[1]}")
        _GLIDE_MESSAGE_REPLACEMENTS+=("${match[2]}")
        _GLIDE_MESSAGE_STARTS+=("${match[3]}")
        _GLIDE_MESSAGE_ENDS+=("${match[4]}")
        (( ++message_count ))
        ;;
      APPLY64\ *)
        if (( apply64_count != 0 )); then
          _glide_report_error "Glide protocol error: duplicate APPLY64 record."
          return 1
        fi
        if (( phase != 1 )); then
          _glide_report_error "Glide protocol error: misplaced APPLY64 record."
          return 1
        fi
        _GLIDE_APPLY64="${line#APPLY64 }"
        if [[ -z "$_GLIDE_APPLY64" ]] || ! [[ "$_GLIDE_APPLY64" =~ $base64_re ]]; then
          _glide_report_error "Glide protocol error: invalid APPLY64 payload."
          return 1
        fi
        phase=2
        (( ++apply64_count ))
        ;;
      APPLY\ *)
        if (( apply_count != 0 )); then
          _glide_report_error "Glide protocol error: duplicate APPLY record."
          return 1
        fi
        if (( phase != 0 )) || (( message_count == 0 )); then
          _glide_report_error "Glide protocol error: misplaced APPLY record."
          return 1
        fi
        phase=1
        (( ++apply_count ))
        ;;
      *)
        _glide_report_error "Glide protocol error: unknown record."
        return 1
        ;;
    esac
  done <<< "$output"

  if (( message_count == 0 && apply_count == 0 && apply64_count == 0 )); then
    _glide_report_error "Glide protocol error: nonempty output contains no records."
    return 1
  fi
  if (( message_count == 0 || apply_count != 1 || apply64_count != 1 )); then
    _glide_report_error "Glide protocol error: incomplete correction records."
    return 1
  fi
  if ! _glide_decode_apply64 "$_GLIDE_APPLY64"; then
    return 1
  fi
  if ! _glide_validate_corrections "$original_buffer" "$_GLIDE_DECODED_BUFFER"; then
    _GLIDE_DECODED_BUFFER=""
    return 1
  fi

  GLIDE_LAST_HINT="${(j:, :)hints}"
  _GLIDE_HAS_CORRECTION=1
}

# Clear every observable check result before a fresh invocation or cache replay.
_glide_clear_check_state() {
  GLIDE_LAST_HINT=""
  GLIDE_LAST_ERROR=""
  _GLIDE_CHECK_OUTPUT=""
  _GLIDE_APPLY64=""
  _GLIDE_DECODED_BUFFER=""
  _GLIDE_HAS_CORRECTION=0
  _GLIDE_MESSAGE_STARTS=()
  _GLIDE_MESSAGE_ENDS=()
  _GLIDE_MESSAGE_ORIGINALS=()
  _GLIDE_MESSAGE_REPLACEMENTS=()
}

# Snapshot a completed check, including errors and validated protocol state.
_glide_cache_check_result() {
  _GLIDE_CACHE_VALID=1
  _GLIDE_CACHE_BIN="$GLIDE_BIN"
  _GLIDE_CACHE_BUFFER="$1"
  _GLIDE_CACHE_STATUS="$2"
  _GLIDE_CACHE_OUTPUT="$_GLIDE_CHECK_OUTPUT"
  _GLIDE_CACHE_APPLY64="$_GLIDE_APPLY64"
  _GLIDE_CACHE_DECODED_BUFFER="$_GLIDE_DECODED_BUFFER"
  _GLIDE_CACHE_HAS_CORRECTION="$_GLIDE_HAS_CORRECTION"
  _GLIDE_CACHE_HINT="$GLIDE_LAST_HINT"
  _GLIDE_CACHE_ERROR="$GLIDE_LAST_ERROR"
  _GLIDE_CACHE_MESSAGE_STARTS=("${_GLIDE_MESSAGE_STARTS[@]}")
  _GLIDE_CACHE_MESSAGE_ENDS=("${_GLIDE_MESSAGE_ENDS[@]}")
  _GLIDE_CACHE_MESSAGE_ORIGINALS=("${_GLIDE_MESSAGE_ORIGINALS[@]}")
  _GLIDE_CACHE_MESSAGE_REPLACEMENTS=("${_GLIDE_MESSAGE_REPLACEMENTS[@]}")
}

# Restore the exact state and return status of a previously completed check.
_glide_restore_cached_check() {
  _GLIDE_CHECK_OUTPUT="$_GLIDE_CACHE_OUTPUT"
  _GLIDE_APPLY64="$_GLIDE_CACHE_APPLY64"
  _GLIDE_DECODED_BUFFER="$_GLIDE_CACHE_DECODED_BUFFER"
  _GLIDE_HAS_CORRECTION="$_GLIDE_CACHE_HAS_CORRECTION"
  _GLIDE_MESSAGE_STARTS=("${_GLIDE_CACHE_MESSAGE_STARTS[@]}")
  _GLIDE_MESSAGE_ENDS=("${_GLIDE_CACHE_MESSAGE_ENDS[@]}")
  _GLIDE_MESSAGE_ORIGINALS=("${_GLIDE_CACHE_MESSAGE_ORIGINALS[@]}")
  _GLIDE_MESSAGE_REPLACEMENTS=("${_GLIDE_CACHE_MESSAGE_REPLACEMENTS[@]}")
  GLIDE_LAST_HINT="$_GLIDE_CACHE_HINT"
  GLIDE_LAST_ERROR="$_GLIDE_CACHE_ERROR"

  if [[ -n "$GLIDE_LAST_ERROR" ]]; then
    zle -M -- "$GLIDE_LAST_ERROR"
  elif [[ -n "$GLIDE_LAST_HINT" ]]; then
    zle -M -- "$GLIDE_LAST_HINT"
  fi
  return "$_GLIDE_CACHE_STATUS"
}

# Invoke Glide and distinguish command, protocol, and correction outcomes.
_glide_run_check() {
  local buffer="$1"
  local check_status

  _glide_clear_check_state
  zle -M -- ""

  if (( _GLIDE_CACHE_VALID )) \
    && [[ "$GLIDE_BIN" == "$_GLIDE_CACHE_BIN" \
      && "$buffer" == "$_GLIDE_CACHE_BUFFER" ]]; then
    _glide_restore_cached_check
    return $?
  fi

  if [[ -z "$buffer" ]]; then
    _GLIDE_CACHE_VALID=0
    return 0
  fi

  _GLIDE_CHECK_OUTPUT="$({
    "$GLIDE_BIN" check --text "$buffer" 2>&1
    check_status=$?
    printf '\034'
    exit "$check_status"
  })"
  check_status=$?
  _GLIDE_CHECK_OUTPUT="${_GLIDE_CHECK_OUTPUT%$'\034'}"

  if (( check_status != 0 )); then
    if [[ -n "$_GLIDE_CHECK_OUTPUT" ]]; then
      _glide_report_error "Glide check failed (exit $check_status): $_GLIDE_CHECK_OUTPUT"
    else
      _glide_report_error "Glide check failed (exit $check_status)."
    fi
    _glide_cache_check_result "$buffer" "$check_status"
    return "$check_status"
  fi

  if ! _glide_parse_output "$_GLIDE_CHECK_OUTPUT" "$buffer"; then
    _glide_cache_check_result "$buffer" 1
    return 1
  fi
  if [[ -n "$GLIDE_LAST_HINT" ]]; then
    zle -M -- "$GLIDE_LAST_HINT"
  fi
  _glide_cache_check_result "$buffer" 0
}

# ZLE entry points preserve normal editing and completion behavior on no-op paths.
_glide_space() {
  zle self-insert || return $?
  _glide_run_check "$BUFFER"
}

# Resolve only bindkey's plain widget form; quoted macro bodies are not widgets.
_glide_tab_resolve_binding() {
  local keymap="$1"
  local binding
  local widget_name
  local binding_re='^"\^I" ([A-Za-z0-9_.:-]+)$'

  binding="$(builtin bindkey -M "$keymap" '^I' 2>/dev/null)" || return 1
  [[ "$binding" =~ $binding_re ]] || return 1
  widget_name="${match[1]}"
  [[ "$widget_name" != glide-tab && "$widget_name" != undefined-key ]] || return 1
  zle -la "$widget_name" >/dev/null 2>&1 || return 1
  REPLY="$widget_name"
}

# Leave non-insertion maps alone, especially completion's menuselect map.
_glide_tab_keymap_is_editable() {
  local keymap="$1"

  case "$keymap" in
    menuselect|.safe|command|isearch|vicmd|viopp|visual)
      return 1
      ;;
  esac
  [[ "$keymap" =~ '^[A-Za-z0-9_.:-]+$' ]]
}

# Install only where the current Tab binding is a registered widget.
_glide_setup_tab_bindings() {
  local -a keymaps=()
  local -a maps_to_bind=()
  local keymap
  local saved_widget

  keymaps=("${(@f)$(builtin bindkey -l 2>/dev/null)}")
  for keymap in "${keymaps[@]}"; do
    _glide_tab_keymap_is_editable "$keymap" || continue
    if _glide_tab_resolve_binding "$keymap"; then
      saved_widget="$REPLY"
      _GLIDE_TAB_FALLBACKS[$keymap]="$saved_widget"
      maps_to_bind+=("$keymap")
    elif [[ "$(builtin bindkey -M "$keymap" '^I' 2>/dev/null)" == '"^I" glide-tab' ]] \
      && [[ -n "${_GLIDE_TAB_FALLBACKS[$keymap]-}" ]]; then
      # Re-sourcing must retain Glide's original target, not save its wrapper.
      maps_to_bind+=("$keymap")
    fi
  done

  zle -N glide-tab _glide_tab
  for keymap in "${maps_to_bind[@]}"; do
    builtin bindkey -M "$keymap" '^I' glide-tab
  done
}

# Public restore hook: run `glide-unload-tab-bindings` to stop intercepting Tab.
# Restore only captured editable maps that still point at Glide's wrapper, so a
# later user or plugin binding wins. The namespaced ZLE widget stays registered
# for safe re-sourcing and is no longer bound by Glide after a successful restore.
glide-unload-tab-bindings() {
  local keymap
  local saved_widget
  local -i restore_status=0

  for keymap in "${(@k)_GLIDE_TAB_FALLBACKS}"; do
    _glide_tab_keymap_is_editable "$keymap" || continue
    saved_widget="${_GLIDE_TAB_FALLBACKS[$keymap]-}"
    [[ -n "$saved_widget" ]] || continue
    [[ "$(builtin bindkey -M "$keymap" '^I' 2>/dev/null)" == '"^I" glide-tab' ]] || continue
    builtin bindkey -M "$keymap" '^I' "$saved_widget" || restore_status=1
  done

  _GLIDE_TAB_FALLBACKS=()
  return "$restore_status"
}

# Delegate with ZLE's widget-context option so the saved widget sees itself.
_glide_delegate_tab() {
  local keymap="${KEYMAP-main}"
  local fallback_widget="${_GLIDE_TAB_FALLBACKS[$keymap]-}"

  [[ -n "$fallback_widget" ]] || return 1
  zle "$fallback_widget" -w
}

_glide_cache_completion_result() {
  _GLIDE_COMPLETION_CACHE_VALID=1
  _GLIDE_COMPLETION_CACHE_BIN="$GLIDE_BIN"
  _GLIDE_COMPLETION_CACHE_PREFIX="$1"
  _GLIDE_COMPLETION_CACHE_CONTEXT="$2"
  _GLIDE_COMPLETION_CACHE_OUTPUT="$3"
}

# Complete only a trusted ASCII word prefix at the end of the current line.
_glide_complete_prefix() {
  setopt localoptions

  local prefix_buffer="$BUFFER"
  local prefix
  local completion_output
  local completion_status=0
  local completion_word
  local completion_line
  local completion_re='^COMPLETION ([A-Za-z]+)$'
  local prefix_re='(^|[^A-Za-z0-9_])([A-Za-z]+)$'
  local prefix_end
  local before=""
  local after=""
  local context=""
  local completion_cache_hit=0

  (( CURSOR > 0 && CURSOR <= ${#BUFFER} )) || return 1
  if (( CURSOR < ${#BUFFER} )) && [[ "${BUFFER[$((CURSOR + 1))]}" != $'\n' ]]; then
    return 1
  fi
  prefix_buffer="${prefix_buffer[1,$CURSOR]}"
  prefix_buffer="${prefix_buffer##*$'\n'}"
  if ! [[ "$prefix_buffer" =~ $prefix_re ]]; then
    return 1
  fi
  prefix="${match[2]}"
  if (( ${#prefix_buffer} > ${#prefix} )); then
    context="${prefix_buffer[1,$((${#prefix_buffer} - ${#prefix}))]}"
  fi

  if (( _GLIDE_COMPLETION_CACHE_VALID )) \
    && [[ "$GLIDE_BIN" == "$_GLIDE_COMPLETION_CACHE_BIN" \
      && "$prefix" == "$_GLIDE_COMPLETION_CACHE_PREFIX" \
      && "$context" == "$_GLIDE_COMPLETION_CACHE_CONTEXT" ]]; then
    completion_output="$_GLIDE_COMPLETION_CACHE_OUTPUT"
    completion_cache_hit=1
  else
    completion_output="$({
      "$GLIDE_BIN" complete --prefix "$prefix" --context "$context" 2>&1
      completion_status=$?
      printf '\034'
      exit "$completion_status"
    })"
    completion_status=$?
    completion_output="${completion_output%$'\034'}"
    (( completion_status == 0 )) || return 1
  fi

  if [[ -z "$completion_output" ]]; then
    if (( ! completion_cache_hit )); then
      _glide_cache_completion_result "$prefix" "$context" ""
    fi
    return 1
  fi

  [[ "$completion_output" == *$'\n' ]] || return 1
  completion_line="${completion_output%$'\n'}"
  [[ "$completion_line" != *$'\n'* ]] || return 1
  [[ "$completion_line" =~ $completion_re ]] || return 1
  completion_word="${match[1]}"
  (( ${#completion_word} > ${#prefix} )) || return 1
  [[ "$completion_word" == "$prefix"* ]] || return 1
  if (( ! completion_cache_hit )); then
    _glide_cache_completion_result "$prefix" "$context" "$completion_output"
  fi

  prefix_end=$((CURSOR - ${#prefix}))
  if (( prefix_end > 0 )); then
    before="${BUFFER[1,$prefix_end]}"
  fi
  if (( CURSOR < ${#BUFFER} )); then
    after="${BUFFER[$((CURSOR + 1)),${#BUFFER}]}"
  fi
  BUFFER="${before}${completion_word}${after}"
  CURSOR=$((${#before} + ${#completion_word}))
  zle redisplay
}

_glide_apply_suggest_completion() {
  setopt localoptions

  local output="$1"
  local completion_line
  local completion_word
  local prefix_buffer="${BUFFER##*$'\n'}"
  local prefix_re='(^|[^A-Za-z0-9_])([A-Za-z]+)$'
  local completion_re='^COMPLETION ([A-Za-z]+)$'
  local prefix
  local prefix_end
  local before=""

  (( CURSOR == ${#BUFFER} && CURSOR > 0 )) || return 1
  [[ "$prefix_buffer" =~ $prefix_re ]] || return 1
  prefix="${match[2]}"

  [[ "$output" == *$'\n' ]] || return 1
  completion_line="${output%$'\n'}"
  [[ "$completion_line" != *$'\n'* ]] || return 1
  [[ "$completion_line" =~ $completion_re ]] || return 1
  completion_word="${match[1]}"
  (( ${#completion_word} > ${#prefix} )) || return 1
  [[ "$completion_word" == "$prefix"* ]] || return 1

  prefix_end=$((CURSOR - ${#prefix}))
  if (( prefix_end > 0 )); then
    before="${BUFFER[1,$prefix_end]}"
  fi
  BUFFER="${before}${completion_word}"
  CURSOR=${#BUFFER}
  zle redisplay
}

_glide_run_suggest() {
  local buffer="$1"
  local suggest_status=0

  _glide_clear_check_state
  zle -M -- ""
  if (( _GLIDE_SUGGEST_CACHE_VALID )) \
    && [[ "$GLIDE_BIN" == "$_GLIDE_SUGGEST_CACHE_BIN" \
      && "$buffer" == "$_GLIDE_SUGGEST_CACHE_BUFFER" ]]; then
    _GLIDE_CHECK_OUTPUT="$_GLIDE_SUGGEST_CACHE_OUTPUT"
    suggest_status="$_GLIDE_SUGGEST_CACHE_STATUS"
  else
    _GLIDE_CHECK_OUTPUT="$({
      "$GLIDE_BIN" suggest --text "$buffer" 2>&1
      suggest_status=$?
      printf '\034'
      exit "$suggest_status"
    })"
    suggest_status=$?
    _GLIDE_CHECK_OUTPUT="${_GLIDE_CHECK_OUTPUT%$'\034'}"
    _GLIDE_SUGGEST_CACHE_VALID=1
    _GLIDE_SUGGEST_CACHE_BIN="$GLIDE_BIN"
    _GLIDE_SUGGEST_CACHE_BUFFER="$buffer"
    _GLIDE_SUGGEST_CACHE_STATUS="$suggest_status"
    _GLIDE_SUGGEST_CACHE_OUTPUT="$_GLIDE_CHECK_OUTPUT"
  fi

  if (( suggest_status != 0 )); then
    if [[ -n "$_GLIDE_CHECK_OUTPUT" ]]; then
      _glide_report_error "Glide suggest failed (exit $suggest_status): $_GLIDE_CHECK_OUTPUT"
    else
      _glide_report_error "Glide suggest failed (exit $suggest_status)."
    fi
    return "$suggest_status"
  fi

  case "$_GLIDE_CHECK_OUTPUT" in
    MESSAGE\ *|APPLY\ *|APPLY64\ *)
      if ! _glide_parse_output "$_GLIDE_CHECK_OUTPUT" "$buffer"; then
        return 1
      fi
      if [[ -n "$GLIDE_LAST_HINT" ]]; then
        zle -M -- "$GLIDE_LAST_HINT"
      fi
      ;;
    *)
      GLIDE_LAST_ERROR=""
      GLIDE_LAST_HINT=""
      ;;
  esac
}

_glide_tab() {
  if (( CURSOR == ${#BUFFER} )); then
    _glide_run_suggest "$BUFFER"
    local suggest_status=$?
    (( suggest_status == 0 )) || return "$suggest_status"

    if (( _GLIDE_HAS_CORRECTION )); then
      BUFFER="$_GLIDE_DECODED_BUFFER"
      CURSOR=${#BUFFER}
      zle redisplay
      return $?
    fi

    _glide_apply_suggest_completion "$_GLIDE_CHECK_OUTPUT" && return 0
    _glide_delegate_tab
    return $?
  fi

  _glide_run_check "$BUFFER"
  local check_status=$?
  (( check_status == 0 )) || return "$check_status"

  if (( _GLIDE_HAS_CORRECTION )); then
    BUFFER="$_GLIDE_DECODED_BUFFER"
    CURSOR=${#BUFFER}
    zle redisplay
    return $?
  fi

  _glide_complete_prefix && return 0
  _glide_delegate_tab
}

_glide_enter() {
  _glide_run_check "$BUFFER"
  zle accept-line
}

zle -N glide-space _glide_space
zle -N glide-enter _glide_enter

bindkey ' ' glide-space
_glide_setup_tab_bindings
bindkey '^M' glide-enter
