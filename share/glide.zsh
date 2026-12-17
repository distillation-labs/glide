typeset -g GLIDE_BIN="${GLIDE_BIN:-glide}"
typeset -g GLIDE_LAST_HINT=""
typeset -g GLIDE_LAST_ERROR=""
typeset -g _GLIDE_CHECK_OUTPUT=""
typeset -g _GLIDE_APPLY64=""
typeset -g _GLIDE_DECODED_BUFFER=""
typeset -g _GLIDE_HAS_CORRECTION=0

_glide_report_error() {
  GLIDE_LAST_ERROR="$1"
  GLIDE_LAST_HINT=""
  zle -M -- "$GLIDE_LAST_ERROR"
  return 1
}

_glide_decode_apply64() {
  local payload="$1"
  local decoded_with_sentinel
  local decode_status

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

  _GLIDE_DECODED_BUFFER="$decoded_with_sentinel"
}

_glide_parse_output() {
  local output="$1"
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
  GLIDE_LAST_HINT=""
  GLIDE_LAST_ERROR=""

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
        if ! [[ "$_GLIDE_APPLY64" =~ $base64_re ]]; then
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
    return 0
  fi
  if (( message_count == 0 || apply_count != 1 || apply64_count != 1 )); then
    _glide_report_error "Glide protocol error: incomplete correction records."
    return 1
  fi
  if ! _glide_decode_apply64 "$_GLIDE_APPLY64"; then
    return 1
  fi

  GLIDE_LAST_HINT="${(j:, :)hints}"
  _GLIDE_HAS_CORRECTION=1
}

_glide_run_check() {
  local buffer="$1"
  local check_status

  GLIDE_LAST_HINT=""
  GLIDE_LAST_ERROR=""
  _GLIDE_CHECK_OUTPUT=""
  _GLIDE_APPLY64=""
  _GLIDE_DECODED_BUFFER=""
  _GLIDE_HAS_CORRECTION=0
  zle -M -- ""

  [[ -z "$buffer" ]] && return 0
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
    return "$check_status"
  fi

  if ! _glide_parse_output "$_GLIDE_CHECK_OUTPUT"; then
    return 1
  fi
  if [[ -n "$GLIDE_LAST_HINT" ]]; then
    zle -M -- "$GLIDE_LAST_HINT"
  fi
}

_glide_space() {
  zle self-insert || return $?
  _glide_run_check "$BUFFER"
}

_glide_tab() {
  _glide_run_check "$BUFFER"
  local check_status=$?
  (( check_status == 0 )) || return "$check_status"

  if (( _GLIDE_HAS_CORRECTION )); then
    BUFFER="$_GLIDE_DECODED_BUFFER"
    CURSOR=${#BUFFER}
    zle redisplay
    return $?
  fi

  zle expand-or-complete
}

_glide_enter() {
  _glide_run_check "$BUFFER"
  zle accept-line
}

zle -N glide-space _glide_space
zle -N glide-tab _glide_tab
zle -N glide-enter _glide_enter

bindkey ' ' glide-space
bindkey '^I' glide-tab
bindkey '^M' glide-enter
