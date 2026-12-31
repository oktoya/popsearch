#!/bin/sh
# Starts the server at once. Claude Code is not part of the image: if it is missing, it is
# downloaded in the background into $POPSEARCH_CLAUDE_DIR/$POPSEARCH_CLAUDE_VERSION (on its own
# volume). $POPSEARCH_CLAUDE_DIR/current is a relative link to the version in use, so that the path
# $POPSEARCH_CLAUDE_DIR/current/bin/claude stays the same. $POPSEARCH_CLAUDE_DIR/state holds one word for the
# server while `claude` is missing: downloading, no-token, cannot-run or failed.
# No `set -e`: nothing here may keep the server from starting.

version=${POPSEARCH_CLAUDE_VERSION:-}
dir=${POPSEARCH_CLAUDE_DIR:-}

log() {
    echo "claude-code: $*" >&2
}

set_state() {
    printf '%s\n' "$1" > "$dir/state.tmp" && mv -f "$dir/state.tmp" "$dir/state"
}

# Points `current` at the wanted version. Relative: other containers may mount the folder elsewhere.
set_current() {
    [ "$(readlink "$dir/current")" = "$version" ] && return 0
    rm -rf "$dir/tmp.current"
    # The rename replaces the old link atomically.
    ln -s "$version" "$dir/tmp.current" && mv -T -f "$dir/tmp.current" "$dir/current" && return 0
    rm -f "$dir/tmp.current"
    log "cannot point current at version $version"
    return 1
}

# For a start with the wanted version present. Old versions are removed only here, not right after
# an install: a program in another container may still be running from them.
tidy() {
    set_current || return
    rm -rf "$dir"/tmp.*
    for old in "$dir"/[0-9]*; do
        if [ -d "$old" ] && [ "$old" != "$dir/$version" ]; then
            rm -rf "$old"
        fi
    done
}

# One attempt. 0: finished (installed, or this CPU cannot run it), 1: the download failed,
# 2: what was downloaded does not work. Sets `reason` (1) and `code` (2).
install_once() {
    reason=
    # What an interrupted install left behind.
    rm -rf "$dir"/tmp.*
    # Inside $dir: the same volume, so the last `mv` is atomic.
    tmp=$(mktemp -d "$dir/tmp.XXXXXX" 2> /dev/null) || return 1
    env -u CLAUDE_CODE_OAUTH_TOKEN -u POPSEARCH_API_KEY \
        -u POPSEARCH_AZURE_SPEECH_KEY -u POPSEARCH_GOOGLE_TTS_KEY \
        npm install --global --prefix "$tmp" --cache "$tmp/cache" \
        --no-audit --no-fund --no-update-notifier \
        "@anthropic-ai/claude-code@$version" > "$tmp/npm.log" 2>&1 || {
        # The error code (ENOTFOUND, ENOSPC, ...); the last lines are often only hints.
        reason=$(grep -m 1 '^npm error code ' "$tmp/npm.log" | cut -c1-200)
        [ -n "$reason" ] || reason=$(grep '^npm error .*[^[:space:]]' "$tmp/npm.log" |
            grep -v 'A complete log of this run' | tail -n 1 | cut -c1-200)
        return 1
    }
    rm -rf "$tmp/cache" "$tmp/npm.log"
    "$tmp/bin/claude" --version > /dev/null 2>&1
    code=$?
    # A signal (129 or more) means this CPU cannot run it, unless it was killed from outside
    # (137, 143: e.g. out of memory).
    if [ "$code" -ge 129 ] && [ "$code" -ne 137 ] && [ "$code" -ne 143 ]; then
        set_state cannot-run
        log "this CPU cannot run version $version (exit code $code)"
        rm -rf "$tmp"
        return 0
    fi
    [ "$code" -eq 0 ] || return 2
    # mktemp made it 700, and other containers may use it as another user.
    chmod 755 "$tmp"
    rm -rf "${dir:?}/$version"
    mv "$tmp" "$dir/$version" || return 1
    set_current
    rm -f "$dir/state"
    log "version $version is installed"
}

install_loop() {
    delay=30
    broken=0
    while :; do
        install_once
        case $? in
            0) return ;;
            2)
                # Each of these downloads everything again, so only a few per start.
                broken=$((broken + 1))
                problem="version $version does not work (exit code $code)"
                if [ "$broken" -ge 3 ]; then
                    rm -rf "$dir"/tmp.*
                    set_state failed
                    log "$problem, giving up until the next start"
                    return
                fi
                ;;
            *) problem="download failed${reason:+ ($reason)}" ;;
        esac
        rm -rf "$dir"/tmp.*
        log "$problem, trying again in $delay seconds"
        sleep "$delay"
        delay=$((delay * 2))
        if [ "$delay" -gt 600 ]; then
            delay=600
        fi
    done
}

if [ -n "$version" ] && [ -n "$dir" ]; then
    mkdir -p "$dir" 2> /dev/null
    if [ ! -d "$dir" ] || [ ! -w "$dir" ]; then
        log "cannot write $dir"
    elif [ -x "$dir/$version/bin/claude" ]; then
        rm -f "$dir/state"
        tidy
    else
        case ${CLAUDE_CODE_OAUTH_TOKEN:-} in
            *[![:space:]]*)
                set_state downloading
                log "downloading version $version"
                # Started from a subshell so that `init` reaps it, not the server.
                (install_loop &)
                ;;
            *)
                # Only the API is used.
                set_state no-token
                ;;
        esac
    fi
fi

exec popsearch-server
