#!/usr/bin/env zsh

emulate -LR zsh
setopt no_unset
umask 077

probe_child() {
  local state_path="$1"
  local root="$2"
  local probe_line=""
  local main_before
  local main_after
  local menu_before
  local menu_after
  local menu_unchanged=0
  local main_is_glide=0
  local glide_widget_registered=0
  local widget_names

  typeset -gi PROBE_ORIGINAL_COUNT=0
  typeset -gi PROBE_FALLBACK_COUNT=0
  typeset -gi PROBE_MENU_COUNT=0
  typeset -g PROBE_STATE_PATH="$state_path"

  _probe_record() {
    local marker="$1"
    local display_value="${POSTDISPLAY-}"
    [[ -n "$display_value" ]] || display_value='<empty>'
    print -r -- "$marker|$BUFFER|$CURSOR|$display_value|$WIDGET|$LASTWIDGET|$KEYMAP|$PROBE_ORIGINAL_COUNT|$PROBE_FALLBACK_COUNT|$PROBE_MENU_COUNT" > "$PROBE_STATE_PATH"
  }

  _probe_capture() { _probe_record CAPTURE; }
  _probe_show_suffix() {
    POSTDISPLAY='GHOST'
    _probe_record DISPLAY
    zle -R
  }
  _probe_foreign_different() {
    POSTDISPLAY='FOREIGN'
    _probe_record FOREIGN_DIFFERENT
    zle -R
  }
  _probe_foreign_identical() {
    POSTDISPLAY='GHOST'
    _probe_record FOREIGN_IDENTICAL
    zle -R
  }
  _probe_menu_enter() {
    zle -K menuselect
    _probe_record MENU_ENTER
  }
  _probe_menu_tab() {
    (( ++PROBE_MENU_COUNT ))
    _probe_record MENU_TAB
    zle -K main
  }
  _probe_original_tab() {
    (( ++PROBE_ORIGINAL_COUNT ))
    _probe_record ORIGINAL_TAB
  }
  _probe_expand_or_complete() {
    (( ++PROBE_FALLBACK_COUNT ))
    _probe_record FALLBACK
  }
  bindkey -e
  zle -N probe-capture _probe_capture
  zle -N probe-show-suffix _probe_show_suffix
  zle -N probe-foreign-different _probe_foreign_different
  zle -N probe-foreign-identical _probe_foreign_identical
  zle -N probe-menu-enter _probe_menu_enter
  zle -N probe-menu-tab _probe_menu_tab
  zle -N probe-original-tab _probe_original_tab
  # Instrument Glide's literal fallback name; completion behavior is not under test.
  zle -N expand-or-complete _probe_expand_or_complete

  bindkey -N menuselect emacs 2>/dev/null || true
  bindkey -M main '^I' probe-original-tab
  bindkey -M menuselect '^I' probe-menu-tab
  bindkey -M main '^Xp' probe-capture
  bindkey -M main '^Xs' probe-show-suffix
  bindkey -M main '^Xd' probe-foreign-different
  bindkey -M main '^Xo' probe-foreign-identical
  bindkey -M main '^Xm' probe-menu-enter

  main_before="$(bindkey -M main '^I')"
  menu_before="$(bindkey -M menuselect '^I')"
  # Force a deterministic no-result route without invoking a correction engine.
  GLIDE_BIN=/usr/bin/true
  export GLIDE_BIN
  source "$root/share/glide.zsh" || return 1
  main_after="$(bindkey -M main '^I')"
  menu_after="$(bindkey -M menuselect '^I')"
  [[ "$menu_before" == "$menu_after" ]] && menu_unchanged=1
  [[ "$main_after" == *glide-tab* ]] && main_is_glide=1
  widget_names="$(zle -l)"
  [[ "$widget_names" == *glide-tab* ]] && glide_widget_registered=1

  print -r -- "READY|$main_before|$main_after|$menu_before|$menu_after|$menu_unchanged|$main_is_glide|$glide_widget_registered" > "$state_path"
  stty -echo </dev/tty 2>/dev/null || true
  vared -p 'ZLE-PROBE> ' probe_line
}

typeset -g PROBE_STATE_PATH=''
typeset -g PROBE_PTY="glide-zpty-probe-$$"
typeset -g PROBE_TRANSCRIPT=''
typeset -g PROBE_STATE_LINE=''
typeset -g PROBE_DISPLAY_BUFFER=''
typeset -g PROBE_DISPLAY_CURSOR=''
typeset -g PROBE_DISPLAY_VALUE=''
typeset -ga PROBE_FIELDS=()
typeset -gi PROBE_PTY_STARTED=0

probe_cleanup() {
  if (( PROBE_PTY_STARTED )); then
    zpty -d "$PROBE_PTY" 2>/dev/null || true
  fi
  if [[ -n "$PROBE_STATE_PATH" ]]; then
    command rm -f "$PROBE_STATE_PATH"
  fi
}

TRAPEXIT() { probe_cleanup; }

probe_fail() {
  print -u2 -r -- "FAIL: $1"
  exit 1
}

probe_drain_output() {
  local chunk=''
  if zpty -r -t "$PROBE_PTY" chunk; then
    PROBE_TRANSCRIPT+="$chunk"
  fi
}

probe_wait_state() {
  local expected="$1"
  local current=''
  local -i attempt
  for (( attempt = 0; attempt < 250; ++attempt )); do
    if [[ -r "$PROBE_STATE_PATH" ]]; then
      current="$(<"$PROBE_STATE_PATH")"
      if [[ "$current" == "$expected" || "$current" == "$expected|"* ]]; then
        PROBE_STATE_LINE="$current"
        PROBE_FIELDS=("${(@s:|:)PROBE_STATE_LINE}")
        return 0
      fi
    fi
    probe_drain_output
    sleep 0.01
  done
  probe_drain_output
  probe_fail "timed out waiting for $expected sentinel (last state: ${current:-<none>}; pty output: ${(qq)PROBE_TRANSCRIPT})"
}

probe_assert() {
  [[ "$1" == "$2" ]] || probe_fail "$3 (observed '$1', expected '$2')"
}

probe_send() {
  zpty -w -n "$PROBE_PTY" "$1" || probe_fail "could not send synthetic PTY input"
}

probe_wait_for_render() {
  local render_fragment=$'AB\b\e[1C'GHOST
  local -i attempt
  for (( attempt = 0; attempt < 150; ++attempt )); do
    probe_drain_output
    [[ "$PROBE_TRANSCRIPT" == *"$render_fragment"* ]] && return 0
    sleep 0.01
  done
  probe_fail "real ZLE redraw did not move to the end of AB before emitting GHOST (pty output: ${(qq)PROBE_TRANSCRIPT})"
}

if [[ "${1:-}" == --zpty-child ]]; then
  probe_child "$2" "$3"
  exit $?
fi

if [[ "$ZSH_VERSION" != 5.9* ]]; then
  probe_fail "this probe requires zsh 5.9.x; found $ZSH_VERSION"
fi

typeset temp_root='/private/var/folders/q_/0fztbtcj2ml4mrxfz777_ndh0000gn/T/opencode'
[[ -d "$temp_root" && -w "$temp_root" ]] || probe_fail "approved temporary directory is unavailable"
PROBE_STATE_PATH="$temp_root/glide-zpty-probe-${$}-${RANDOM}.state"
[[ ! -e "$PROBE_STATE_PATH" ]] || probe_fail "refusing to overwrite an existing state file"

zmodload zsh/zpty || probe_fail "could not load zsh/zpty"
typeset zsh_bin="$(command -v zsh)"
typeset script_path="${0:A}"
typeset repo_root="${script_path:h:h}"
typeset child_command="TERM=xterm-256color ${(q)zsh_bin} -f -i ${(q)script_path} --zpty-child ${(q)PROBE_STATE_PATH} ${(q)repo_root}"
zpty -b "$PROBE_PTY" "$child_command" || probe_fail "could not start the real ZLE pseudo-terminal child"
PROBE_PTY_STARTED=1

probe_wait_state READY
[[ "${PROBE_FIELDS[2]}" == *probe-original-tab* ]] || probe_fail "test setup did not install a custom Tab widget before Glide"
[[ "${PROBE_FIELDS[3]}" == *glide-tab* ]] || probe_fail "current Glide did not replace the main Tab binding"
probe_assert "${PROBE_FIELDS[6]}" 1 "current Glide changed the menuselect Tab binding"
probe_assert "${PROBE_FIELDS[7]}" 1 "current Glide did not bind main Tab to glide-tab"
probe_assert "${PROBE_FIELDS[8]}" 1 "current Glide did not register a real glide-tab ZLE widget"
print -r -- "PASS: real zsh/zpty child started under zsh $ZSH_VERSION; glide-tab is a registered ZLE widget bound to main Tab."

probe_send 'AB'
probe_send $'\002'
probe_send $'\030p'
probe_wait_state CAPTURE
probe_assert "${PROBE_FIELDS[2]}" AB "real ZLE BUFFER did not contain the synthetic input"
probe_assert "${PROBE_FIELDS[3]}" 1 "real ZLE CURSOR did not move between the two synthetic characters"
print -r -- "PASS: real ZLE reported BUFFER=${PROBE_FIELDS[2]} and CURSOR=${PROBE_FIELDS[3]} after typing AB and moving left once."

probe_send $'\030s'
probe_wait_state DISPLAY
probe_wait_for_render
probe_assert "${PROBE_FIELDS[2]}" AB "setting POSTDISPLAY changed the editable BUFFER"
probe_assert "${PROBE_FIELDS[3]}" 1 "POSTDISPLAY test did not retain the middle cursor anchor"
probe_assert "${PROBE_FIELDS[4]}" GHOST "real ZLE did not retain the synthetic POSTDISPLAY value"
PROBE_DISPLAY_BUFFER="${PROBE_FIELDS[2]}"
PROBE_DISPLAY_CURSOR="${PROBE_FIELDS[3]}"
PROBE_DISPLAY_VALUE="${PROBE_FIELDS[4]}"
print -r -- "PASS: with CURSOR=1, the real redraw moved to the end of AB before emitting GHOST; BUFFER stayed AB, confirming display-only end anchoring."

probe_send $'\030d'
probe_wait_state FOREIGN_DIFFERENT
probe_assert "${PROBE_FIELDS[2]}" AB "different foreign-display probe changed BUFFER"
probe_assert "${PROBE_FIELDS[4]}" FOREIGN "different foreign display was not retained in POSTDISPLAY"
print -r -- "PASS: a different non-empty foreign display is observable as POSTDISPLAY=FOREIGN; the scalar contains no writer identity."

probe_send $'\030o'
probe_wait_state FOREIGN_IDENTICAL
probe_assert "${PROBE_FIELDS[2]}" "$PROBE_DISPLAY_BUFFER" "identical-suffix probe changed BUFFER"
probe_assert "${PROBE_FIELDS[3]}" "$PROBE_DISPLAY_CURSOR" "identical-suffix probe changed CURSOR"
probe_assert "${PROBE_FIELDS[4]}" "$PROBE_DISPLAY_VALUE" "identical-suffix collision did not reproduce the same display text"
print -r -- "LIMITATION: an external writer replacing POSTDISPLAY with the identical GHOST suffix produces the same ZLE-visible BUFFER/CURSOR/POSTDISPLAY values; ZLE exposes no independent owner token."

probe_send $'\030d'
probe_wait_state FOREIGN_DIFFERENT
probe_send $'\030m'
probe_wait_state MENU_ENTER
probe_assert "${PROBE_FIELDS[7]}" menuselect "probe did not activate the menuselect keymap"
probe_send $'\011'
probe_wait_state MENU_TAB
probe_assert "${PROBE_FIELDS[5]}" probe-menu-tab "menuselect Tab did not invoke its configured widget"
probe_assert "${PROBE_FIELDS[7]}" menuselect "menuselect Tab widget did not observe the active menu keymap"
probe_assert "${PROBE_FIELDS[10]}" 1 "menuselect Tab widget did not run exactly once"
print -r -- "PASS: current Glide left the menuselect Tab binding untouched; a real Tab in that map invoked probe-menu-tab once."

probe_send $'\005'
probe_send $'\011'
probe_wait_state FALLBACK
probe_assert "${PROBE_FIELDS[2]}" AB "Glide fallback changed the synthetic BUFFER"
probe_assert "${PROBE_FIELDS[4]}" FOREIGN "Glide's fallback cleared or replaced the non-empty POSTDISPLAY"
probe_assert "${PROBE_FIELDS[8]}" 0 "current Glide unexpectedly delegated to the custom pre-Glide Tab widget"
probe_assert "${PROBE_FIELDS[9]}" 1 "current Glide did not call its instrumented expand-or-complete fallback exactly once"
print -r -- "FAIL ZLE Tab-delegation gate (current source): custom pre-Glide Tab was not called; the hard-coded expand-or-complete fallback ran once."
print -r -- "OBSERVED current fallback context: WIDGET=${PROBE_FIELDS[5]} LASTWIDGET=${PROBE_FIELDS[6]} KEYMAP=${PROBE_FIELDS[7]} POSTDISPLAY=${PROBE_FIELDS[4]}."
print -r -- "LIMITATION: because the saved custom Tab widget was never invoked, its expected WIDGET/LASTWIDGET/keymap preservation cannot be established. Current Glide has a real glide-tab widget, but no observed saved-widget delegation state."

print -r -- "PASS: all input stayed in vared; no shell command was submitted or executed. The PTY child is closed by the bounded cleanup trap."
print -r -- "NOT TESTED: completion-engine behavior (the named fallback is instrumented and GLIDE_BIN=/usr/bin/true forces no-result), plugin load-order compatibility, async/stale-result races, queued edit+Tab+Enter bursts, Unicode/multiline rendering, and shell-command execution paths."
print -r -- "RESULT: probe completed; current-source ZLE safety gate remains FAIL for saved Tab delegation and POSTDISPLAY ownership."
