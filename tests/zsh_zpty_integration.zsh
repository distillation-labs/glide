#!/usr/bin/env zsh

emulate -LR zsh
setopt no_unset
umask 077

typeset -g INTEGRATION_STATE_PATH=''
typeset -g INTEGRATION_PTY="glide-zpty-integration-$$"
typeset -g INTEGRATION_TRANSCRIPT=''
typeset -g INTEGRATION_STATE_LINE=''
typeset -g INTEGRATION_DIRECT_LAST_WIDGET=''
typeset -g INTEGRATION_DIRECT_KEYMAP=''
typeset -g INTEGRATION_VI_DIRECT_LAST_WIDGET=''
typeset -g INTEGRATION_VI_DIRECT_KEYMAP=''
typeset -g INTEGRATION_MENU_BINDING=''
typeset -g INTEGRATION_MACRO_BINDING=''
typeset -ga INTEGRATION_FIELDS=()
typeset -gi INTEGRATION_PTY_STARTED=0

integration_child() {
  local state_path="$1"
  local root="$2"
  local probe_line=''
  local macro_map='glide-integration-macro-map'
  local main_before
  local main_after
  local menu_before
  local menu_after
  local macro_before
  local macro_after
  local vi_before
  local vi_after
  local restored_main
  local restored_vi
  local saved_count_after_unload
  local repeated_main
  local repeated_vi
  local foreign_main
  local foreign_vi

  typeset -gi PROBE_ORIGINAL_COUNT=0
  typeset -gi PROBE_MENU_COUNT=0
  typeset -gi PROBE_VI_COUNT=0
  typeset -g PROBE_STATE_PATH="$state_path"

  _probe_record() {
    local marker="$1"
    print -r -- "$marker|$BUFFER|$CURSOR|$WIDGET|$LASTWIDGET|$KEYMAP|$PROBE_ORIGINAL_COUNT|$PROBE_MENU_COUNT|$PROBE_VI_COUNT" >> "$PROBE_STATE_PATH"
  }

  _probe_original_tab() {
    (( ++PROBE_ORIGINAL_COUNT ))
    _probe_record ORIGINAL_TAB
  }

  _probe_original_vi_tab() {
    (( ++PROBE_VI_COUNT ))
    _probe_record VI_ORIGINAL_TAB
  }

  _probe_enter_viins() {
    zle -K viins
    _probe_record VIINS_ENTER
  }

  _probe_foreign_tab() {
    _probe_record FOREIGN_TAB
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

  bindkey -e
  zle -N probe-original-tab _probe_original_tab
  zle -N probe-original-vi-tab _probe_original_vi_tab
  zle -N probe-menu-enter _probe_menu_enter
  zle -N probe-menu-tab _probe_menu_tab
  zle -N probe-enter-viins _probe_enter_viins
  zle -N probe-foreign-tab _probe_foreign_tab
  bindkey -M main '^I' probe-original-tab
  bindkey -M main '^Xo' probe-original-tab
  bindkey -M main '^Xm' probe-menu-enter
  bindkey -M main '^Xv' probe-enter-viins
  bindkey -M viins '^I' probe-original-vi-tab
  bindkey -M viins '^Xo' probe-original-vi-tab

  bindkey -N menuselect emacs 2>/dev/null || true
  bindkey -M menuselect '^I' probe-menu-tab
  bindkey -N "$macro_map" emacs 2>/dev/null || true
  bindkey -s -M "$macro_map" '^I' 'macro-sentinel'

  main_before="$(bindkey -M main '^I')"
  menu_before="$(bindkey -M menuselect '^I')"
  macro_before="$(bindkey -M "$macro_map" '^I')"
  vi_before="$(bindkey -M viins '^I')"

  GLIDE_BIN=/usr/bin/true
  export GLIDE_BIN
  source "$root/share/glide.zsh" || return 1
  source "$root/share/glide.zsh" || return 1

  main_after="$(bindkey -M main '^I')"
  menu_after="$(bindkey -M menuselect '^I')"
  macro_after="$(bindkey -M "$macro_map" '^I')"
  vi_after="$(bindkey -M viins '^I')"
  print -r -- "READY|$main_before|$main_after|$menu_before|$menu_after|$macro_before|$macro_after|2|$vi_before|$vi_after" > "$state_path"

  glide-unload-tab-bindings || return 1
  restored_main="$(bindkey -M main '^I')"
  restored_vi="$(bindkey -M viins '^I')"
  saved_count_after_unload="${#_GLIDE_TAB_FALLBACKS}"
  glide-unload-tab-bindings || return 1
  repeated_main="$(bindkey -M main '^I')"
  repeated_vi="$(bindkey -M viins '^I')"
  print -r -- "UNLOADED|$restored_main|$restored_vi|$repeated_main|$repeated_vi|$(bindkey -M menuselect '^I')|$(bindkey -M "$macro_map" '^I')|$saved_count_after_unload" >> "$state_path"

  source "$root/share/glide.zsh" || return 1
  bindkey -M main '^I' probe-foreign-tab
  glide-unload-tab-bindings || return 1
  foreign_main="$(bindkey -M main '^I')"
  foreign_vi="$(bindkey -M viins '^I')"
  print -r -- "FOREIGN_UNLOAD|$foreign_main|$foreign_vi" >> "$state_path"

  bindkey -M main '^I' probe-original-tab
  source "$root/share/glide.zsh" || return 1
  source "$root/share/glide.zsh" || return 1
  print -r -- "ACTIVE|$(bindkey -M main '^I')|$(bindkey -M viins '^I')" >> "$state_path"

  stty -echo </dev/tty 2>/dev/null || true
  vared -p 'ZLE-INTEGRATION> ' probe_line
}

integration_cleanup() {
  if (( INTEGRATION_PTY_STARTED )); then
    zpty -d "$INTEGRATION_PTY" 2>/dev/null || true
  fi
  if [[ -n "$INTEGRATION_STATE_PATH" ]]; then
    command rm -f "$INTEGRATION_STATE_PATH"
  fi
}

TRAPEXIT() { integration_cleanup }

integration_fail() {
  print -u2 -r -- "FAIL: $1"
  exit 1
}

integration_drain_output() {
  local chunk=''
  if zpty -r -t "$INTEGRATION_PTY" chunk; then
    INTEGRATION_TRANSCRIPT+="$chunk"
  fi
}

integration_wait_state() {
  local expected="$1"
  local expected_count="${2:-}"
  local count_index="${3:-7}"
  local current=''
  local line
  local -a lines=()
  local -i attempt

  for (( attempt = 0; attempt < 250; ++attempt )); do
    if [[ -r "$INTEGRATION_STATE_PATH" ]]; then
      current="$(<"$INTEGRATION_STATE_PATH")"
      lines=("${(@f)current}")
      for line in "${lines[@]}"; do
        [[ "$line" == "$expected|"* ]] || continue
        INTEGRATION_FIELDS=("${(@s:|:)line}")
        if [[ -z "$expected_count" ]] || [[ "${INTEGRATION_FIELDS[$count_index]-}" == "$expected_count" ]]; then
          INTEGRATION_STATE_LINE="$line"
          return 0
        fi
      done
    fi
    integration_drain_output
    sleep 0.01
  done
  integration_drain_output
  integration_fail "timed out waiting for $expected (last state: ${current:-<none>}; pty output: ${(qq)INTEGRATION_TRANSCRIPT})"
}

integration_assert() {
  [[ "$1" == "$2" ]] || integration_fail "$3 (observed '$1', expected '$2')"
}

integration_send() {
  zpty -w -n "$INTEGRATION_PTY" "$1" || integration_fail 'could not send synthetic PTY input'
}

if [[ "${1:-}" == --zpty-child ]]; then
  integration_child "$2" "$3"
  exit $?
fi

typeset temp_root='/private/var/folders/q_/0fztbtcj2ml4mrxfz777_ndh0000gn/T/opencode'
[[ -d "$temp_root" && -w "$temp_root" ]] || integration_fail 'approved temporary directory is unavailable'
[[ "$ZSH_VERSION" == 5.9* ]] || integration_fail "this integration requires zsh 5.9.x; found $ZSH_VERSION"
INTEGRATION_STATE_PATH="$temp_root/glide-zpty-integration-${$}-${RANDOM}-${RANDOM}.state"
[[ ! -e "$INTEGRATION_STATE_PATH" ]] || integration_fail 'refusing to overwrite an existing state file'

zmodload zsh/zpty || integration_fail 'could not load zsh/zpty'
typeset zsh_bin="$(command -v zsh)"
typeset script_path="${0:A}"
typeset repo_root="${script_path:h:h}"
typeset child_command="TERM=xterm-256color ${(q)zsh_bin} -f -i ${(q)script_path} --zpty-child ${(q)INTEGRATION_STATE_PATH} ${(q)repo_root}"
zpty -b "$INTEGRATION_PTY" "$child_command" || integration_fail 'could not start the real ZLE pseudo-terminal child'
INTEGRATION_PTY_STARTED=1

integration_wait_state READY
integration_assert "${INTEGRATION_FIELDS[8]}" 2 'test child did not source Glide twice'
[[ "${INTEGRATION_FIELDS[2]}" == *probe-original-tab* ]] || integration_fail 'main Tab was not custom-bound before Glide'
[[ "${INTEGRATION_FIELDS[3]}" == *glide-tab* ]] || integration_fail 'Glide did not bind its wrapper on the main keymap'
[[ "${INTEGRATION_FIELDS[4]}" == *probe-menu-tab* ]] || integration_fail 'menuselect did not have its custom Tab widget before Glide'
integration_assert "${INTEGRATION_FIELDS[4]}" "${INTEGRATION_FIELDS[5]}" 'Glide changed the menuselect Tab binding'
[[ "${INTEGRATION_FIELDS[6]}" == *macro-sentinel* ]] || integration_fail 'test setup did not install a macro Tab binding'
integration_assert "${INTEGRATION_FIELDS[6]}" "${INTEGRATION_FIELDS[7]}" 'Glide changed the unresolved macro binding'
[[ "${INTEGRATION_FIELDS[10]}" == *glide-tab* ]] || integration_fail 'Glide did not bind the viins Tab keymap'
INTEGRATION_MENU_BINDING="${INTEGRATION_FIELDS[4]}"
INTEGRATION_MACRO_BINDING="${INTEGRATION_FIELDS[6]}"
print -r -- 'PASS: source-twice setup wrapped custom main and viins Tab widgets; menuselect and macro bindings stayed unchanged.'

integration_wait_state UNLOADED
[[ "${INTEGRATION_FIELDS[2]}" == *probe-original-tab* ]] || integration_fail 'unload did not restore the original main Tab widget'
[[ "${INTEGRATION_FIELDS[3]}" == *probe-original-vi-tab* ]] || integration_fail 'unload did not restore the original viins Tab widget'
integration_assert "${INTEGRATION_FIELDS[2]}" "${INTEGRATION_FIELDS[4]}" 'second unload changed the restored main Tab binding'
integration_assert "${INTEGRATION_FIELDS[3]}" "${INTEGRATION_FIELDS[5]}" 'second unload changed the restored viins Tab binding'
integration_assert "${INTEGRATION_FIELDS[6]}" "$INTEGRATION_MENU_BINDING" 'unload changed the menuselect Tab binding'
integration_assert "${INTEGRATION_FIELDS[7]}" "$INTEGRATION_MACRO_BINDING" 'unload changed the macro Tab binding'
integration_assert "${INTEGRATION_FIELDS[8]}" 0 'unload retained Glide fallback bookkeeping'
print -r -- 'PASS: unload restored both saved bindings, stayed idempotent on a second call, and left menuselect and macro bindings untouched.'

integration_wait_state FOREIGN_UNLOAD
[[ "${INTEGRATION_FIELDS[2]}" == *probe-foreign-tab* ]] || integration_fail 'unload overwrote a later foreign main Tab binding'
[[ "${INTEGRATION_FIELDS[3]}" == *probe-original-vi-tab* ]] || integration_fail 'foreign-binding unload did not restore viins Tab'
print -r -- 'PASS: unload preserved a later foreign main binding while restoring the still-owned viins wrapper.'

integration_wait_state ACTIVE
[[ "${INTEGRATION_FIELDS[2]}" == *glide-tab* ]] || integration_fail 'test setup did not re-enable the main Tab wrapper'
[[ "${INTEGRATION_FIELDS[3]}" == *glide-tab* ]] || integration_fail 'test setup did not re-enable the viins Tab wrapper'

integration_send 'A'
integration_send $'\030o'
integration_wait_state ORIGINAL_TAB 1
INTEGRATION_DIRECT_LAST_WIDGET="${INTEGRATION_FIELDS[5]}"
INTEGRATION_DIRECT_KEYMAP="${INTEGRATION_FIELDS[6]}"
integration_assert "${INTEGRATION_FIELDS[2]}" A 'direct widget control did not retain the synthetic buffer'
integration_assert "${INTEGRATION_FIELDS[3]}" 1 'direct widget control observed the wrong cursor'
integration_assert "${INTEGRATION_FIELDS[4]}" probe-original-tab 'direct widget control observed the wrong WIDGET'
integration_assert "$INTEGRATION_DIRECT_LAST_WIDGET" self-insert 'direct widget control observed the wrong LASTWIDGET'
integration_assert "$INTEGRATION_DIRECT_KEYMAP" main 'direct widget control observed the wrong keymap'

integration_send $'\025'
integration_send 'A'
integration_send $'\011'
integration_wait_state ORIGINAL_TAB 2
integration_assert "${INTEGRATION_FIELDS[2]}" A 'saved-widget fallback changed the synthetic buffer'
integration_assert "${INTEGRATION_FIELDS[3]}" 1 'saved-widget fallback changed the cursor'
integration_assert "${INTEGRATION_FIELDS[4]}" probe-original-tab 'saved widget did not observe its own WIDGET name'
integration_assert "${INTEGRATION_FIELDS[5]}" "$INTEGRATION_DIRECT_LAST_WIDGET" 'saved widget did not preserve LASTWIDGET context'
integration_assert "${INTEGRATION_FIELDS[6]}" "$INTEGRATION_DIRECT_KEYMAP" 'saved widget did not preserve the active keymap'
integration_assert "${INTEGRATION_FIELDS[7]}" 2 'custom Tab widget was not called exactly once for fallback'
print -r -- 'PASS: no-result Tab delegated once to the exact saved widget with matching WIDGET, LASTWIDGET, and KEYMAP context.'

integration_send $'\030m'
integration_wait_state MENU_ENTER
integration_send $'\011'
integration_wait_state MENU_TAB
integration_assert "${INTEGRATION_FIELDS[4]}" probe-menu-tab 'menuselect did not invoke its configured Tab widget'
integration_assert "${INTEGRATION_FIELDS[6]}" menuselect 'menuselect widget observed the wrong keymap'
integration_assert "${INTEGRATION_FIELDS[8]}" 1 'menuselect Tab widget did not run exactly once'
print -r -- 'PASS: a real Tab in menuselect invoked its unchanged widget exactly once.'

integration_send $'\025'
integration_send $'\030v'
integration_wait_state VIINS_ENTER
integration_assert "${INTEGRATION_FIELDS[6]}" viins 'test widget did not activate the viins keymap'
integration_send 'V'
integration_send $'\030o'
integration_wait_state VI_ORIGINAL_TAB 1 9
INTEGRATION_VI_DIRECT_LAST_WIDGET="${INTEGRATION_FIELDS[5]}"
INTEGRATION_VI_DIRECT_KEYMAP="${INTEGRATION_FIELDS[6]}"
integration_assert "${INTEGRATION_FIELDS[2]}" V 'direct viins widget control did not retain the synthetic buffer'
integration_assert "${INTEGRATION_FIELDS[3]}" 1 'direct viins widget control observed the wrong cursor'
integration_assert "${INTEGRATION_FIELDS[4]}" probe-original-vi-tab 'direct viins widget control observed the wrong WIDGET'
integration_assert "$INTEGRATION_VI_DIRECT_LAST_WIDGET" self-insert 'direct viins widget control observed the wrong LASTWIDGET'
integration_assert "$INTEGRATION_VI_DIRECT_KEYMAP" viins 'direct widget control did not observe KEYMAP=viins'

integration_send 'W'
integration_send $'\011'
integration_wait_state VI_ORIGINAL_TAB 2 9
integration_assert "${INTEGRATION_FIELDS[2]}" VW 'viins saved-widget fallback changed the synthetic buffer'
integration_assert "${INTEGRATION_FIELDS[3]}" 2 'viins saved-widget fallback changed the cursor'
integration_assert "${INTEGRATION_FIELDS[4]}" probe-original-vi-tab 'viins saved widget did not observe its own WIDGET name'
integration_assert "${INTEGRATION_FIELDS[5]}" "$INTEGRATION_VI_DIRECT_LAST_WIDGET" 'viins saved widget did not preserve LASTWIDGET context'
integration_assert "${INTEGRATION_FIELDS[6]}" "$INTEGRATION_VI_DIRECT_KEYMAP" 'viins saved widget did not preserve the active keymap'
integration_assert "${INTEGRATION_FIELDS[9]}" 2 'viins custom Tab widget was not called exactly once for fallback'
print -r -- 'PASS: no-result viins Tab delegated once to its saved widget with matching WIDGET, LASTWIDGET, and KEYMAP=viins.'

print -r -- 'PASS: synthetic input stayed in vared; the test does not execute a shell command.'
