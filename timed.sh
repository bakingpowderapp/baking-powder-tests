#!/bin/bash
set -o pipefail
suite=$1
shift
tint=()
for arg in "$@"; do
    case $arg in
        --list | --help | -h) exec "$suite" "$@" ;;
        --color | --color=*) tinted=1 ;;
    esac
done
if [ -t 1 ] && [ -z "$tinted" ]; then
    tint=(--color always)
fi
case ${suite##*/} in
    timing-*) export RUST_TEST_THREADS=1 ;;
esac
RUSTC_BOOTSTRAP=1 nice -n 10 "$suite" -Z unstable-options --report-time ${tint[@]+"${tint[@]}"} "$@" | perl -ne '
    BEGIN { $| = 1 }
    print;
    s/\e\[[0-9;]*m//g;
    push @took, [$2, $1] if /^test (\S+) .*<([\d.]+)s>/;
    END {
        @took = grep { $_->[0] >= 0.1 } sort { $b->[0] <=> $a->[0] } @took;
        exit unless @took;
        print "slowest:\n";
        printf "%8.2fs  %s\n", @$_ for @took[0 .. ($#took < 19 ? $#took : 19)];
        print "\n";
    }
'
