#!/usr/bin/env bash
# Runs a Gradle command and ends it when it prints nothing for -m minutes,
# after taking what's needed to tell where it was stuck. Without it, a build
# that waits forever keeps CI's job until its time limit, and the log ends at
# the last task that started without saying what it waits for.
#
#   scripts/gradle-watchdog.sh [-m 6] [-d stuck-gradle] -- ./gradlew testDebugUnitTest --no-daemon
#
# For a stuck build, the watchdog
#  * writes the stacks of every JVM the build started (Gradle, its workers,
#    the tests) to -d, twice, 10 seconds apart: a thread that moved, or whose
#    cpu= grew, between the two is working; the others wait;
#  * prints those of the threads that run the build's own work;
#  * ends the command and those JVMs, and fails.
# Other builds' JVMs are left alone. The exit code is the command's, or 124
# for a stuck build. Linux only; needs a JDK, and a Gradle of its own
# (--no-daemon): a daemon that was already running isn't the command's.

set -uo pipefail

minutes=6
dumps=stuck-gradle
while getopts "m:d:" option; do
  case $option in
    m) minutes=$OPTARG ;;
    d) dumps=$OPTARG ;;
    *) exit 2 ;;
  esac
done
shift $((OPTIND - 1))
[ $# -gt 0 ] || { echo "no command to run: scripts/gradle-watchdog.sh -- ./gradlew …" >&2; exit 2; }

limit=$(awk "BEGIN { print int($minutes * 60) }")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
jdk=${JAVA_HOME:+$JAVA_HOME/bin/}

# The JVMs the command started, "<pid> <main class or jar>": they inherit a
# variable of its environment, wherever Gradle's daemon puts them in the
# process tree.
export GRADLE_WATCHDOG=$$
started() {
  "${jdk}jps" -l | while read -r pid main; do
    if [ "$main" != jdk.jcmd/sun.tools.jps.Jps ] && grep -qzx "GRADLE_WATCHDOG=$GRADLE_WATCHDOG" "/proc/$pid/environ" 2> /dev/null; then
      echo "$pid $main"
    fi
  done
}

# Through a file rather than a pipe: what the build leaves running would keep
# a pipe open after the command has ended. Each `cat <&3` prints what's new.
touch "$work/output"
exec 3< "$work/output"
"$@" > "$work/output" 2>&1 3<&- &
command=$!
trap 'kill "$command" 2> /dev/null; exit 130' INT TERM

stuck=
size=0
quiet_since=$SECONDS
while kill -0 "$command" 2> /dev/null; do
  sleep 1
  cat <&3
  now=$(wc -c < "$work/output")
  if [ "$now" != "$size" ]; then
    size=$now
    quiet_since=$SECONDS
  elif [ $((SECONDS - quiet_since)) -ge "$limit" ]; then
    stuck=1
    break
  fi
done
if [ -z "$stuck" ]; then
  wait "$command"
  code=$?
  cat <&3
  exit $code
fi

echo "::error::Gradle has printed nothing for $minutes minutes: the build is stuck. What its threads wait for follows, then it is ended."
mkdir -p "$dumps"
for round in 1 2; do
  [ $round = 2 ] && sleep 10
  while read -r pid main; do
    [ -n "$pid" ] || continue
    name=$(basename "$main" .jar)
    timeout 30 "${jdk}jcmd" "$pid" Thread.print -l > "$dumps/${name##*.}-$pid-$round.txt" 2>&1
  done <<< "$(started)"
done
# Every thread is in the files. The log gets the ones that do the build's
# work (Gradle's workers, the pools they hand work to, the tests), and a
# deadlock when Java found one.
for file in "$dumps"/*-2.txt; do
  [ -e "$file" ] || continue
  echo "::group::$(basename "$file" -2.txt)"
  awk 'BEGIN { RS = ""; ORS = "\n\n" }
    /^Found .* deadlock/ { deadlock = 1 }
    deadlock || /^"(Execution worker|WorkerExecutor|Unconstrained build operations|Daemon worker|ForkJoinPool|Test worker|SDK |main|Main Thread|included builds)/ && /\n[ \t]+at /' "$file"
  echo "::endgroup::"
done
[ -z "$(ls "$dumps")" ] || echo "The stacks of all threads are in $dumps."
while read -r pid main; do
  [ -n "$pid" ] || continue
  echo "Ending $main ($pid)"
  kill -9 "$pid"
done <<< "$(started)"
{ kill -9 "$command"; wait "$command"; } 2> /dev/null
exit 124
