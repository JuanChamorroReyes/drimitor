#!/usr/bin/perl
# Prepara Geist para Drimitor: las cifras normales pasan a ser las de ancho fijo
# (función "tnum" de la propia fuente), para que los números no bailen al cambiar.
# Uso: perl tools/geist-tabular.pl Geist-SemiBold.ttf assets/Geist-SemiBold.ttf
use strict; use warnings;
my ($in, $out) = @ARGV;
open my $f, '<:raw', $in or die "$in: $!"; my $d = do { local $/; <$f> }; close $f;
sub u16 { unpack 'n', substr $_[0], $_[1], 2 } sub u32 { unpack 'N', substr $_[0], $_[1], 4 }

my (%t, @tags);
for my $i (0 .. u16($d, 4) - 1) {
    my ($tag, undef, $off, $len) = unpack 'a4N3', substr $d, 12 + 16 * $i, 16;
    push @tags, $tag; $t{$tag} = substr $d, $off, $len;
}

# Sustituciones simples de "tnum".
my $g = $t{GSUB}; my ($fl, $ll) = (u16($g, 6), u16($g, 8)); my %sub;
for my $i (0 .. u16($g, $fl) - 1) {
    my $r = $fl + 2 + 6 * $i;
    next if substr($g, $r, 4) ne 'tnum';
    my $ft = $fl + u16($g, $r + 4);
    for my $j (0 .. u16($g, $ft + 2) - 1) {
        my $l = $ll + u16($g, $ll + 2 + 2 * u16($g, $ft + 4 + 2 * $j));
        my $type = u16($g, $l);
        for my $k (0 .. u16($g, $l + 4) - 1) {
            my $s = $l + u16($g, $l + 6 + 2 * $k); my $ty = $type;
            if ($ty == 7) { $ty = u16($g, $s + 2); $s += u32($g, $s + 4) }
            die "tnum usa una sustitución de tipo $ty" if $ty != 1;
            my $c = $s + u16($g, $s + 2); my @cov;
            if (u16($g, $c) == 1) { @cov = map { u16($g, $c + 4 + 2 * $_) } 0 .. u16($g, $c + 2) - 1 }
            else { push @cov, u16($g, $c + 4 + 6 * $_) .. u16($g, $c + 6 + 6 * $_) for 0 .. u16($g, $c + 2) - 1 }
            $sub{$cov[$_]} //= u16($g, $s) == 1 ? ($cov[$_] + u16($g, $s + 4)) & 0xFFFF : u16($g, $s + 6 + 2 * $_) for 0 .. $#cov;
        }
    }
}

# Tabla de caracteres (formato 4), rehecha con esas cifras.
my $m = $t{cmap}; my %map;
for my $i (0 .. u16($m, 2) - 1) {
    my ($p, $e, $o) = unpack 'nnN', substr $m, 4 + 8 * $i, 8;
    next unless $p == 3 && $e == 1 && u16($m, $o) == 4;
    my $n = u16($m, $o + 6) / 2;
    for my $s (0 .. $n - 1) {
        my ($end, $start, $delta) = map { u16($m, $o + $_ + 2 * $s) } 14, 16 + 2 * $n, 16 + 4 * $n;
        my $ra = $o + 16 + 6 * $n + 2 * $s; my $ro = u16($m, $ra);
        for my $c ($start .. $end) {
            next if $c == 0xFFFF;
            my $v = $ro ? u16($m, $ra + $ro + 2 * ($c - $start)) : $c;
            $v = ($v + $delta) & 0xFFFF if $v || !$ro;
            $map{$c} = $v if $v;
        }
    }
}
for (0x30 .. 0x39) { $map{$_} = $sub{$map{$_}} // die "sin cifra fija para " . chr }
my @seg;
for my $c (sort { $a <=> $b } keys %map) {
    my $dl = ($map{$c} - $c) & 0xFFFF;
    if (@seg && $seg[-1][1] == $c - 1 && $seg[-1][2] == $dl) { $seg[-1][1] = $c } else { push @seg, [$c, $c, $dl] }
}
push @seg, [0xFFFF, 0xFFFF, 1];
my $n = @seg; my $e = int(log($n) / log(2) + 1e-9); my $sr = 2 * 2 ** $e;
my $body = pack('n4', 2 * $n, $sr, $e, 2 * $n - $sr) . pack('n*', map { $$_[1] } @seg) . pack('n', 0)
    . pack('n*', map { $$_[0] } @seg) . pack('n*', map { $$_[2] } @seg) . pack('n*', (0) x $n);
$t{cmap} = pack("n2 nnN nnN", 0, 2, 0, 3, 20, 3, 1, 20) . pack('n3', 4, 6 + length $body, 0) . $body;

# Nombre propio: así Windows no la confunde con una Geist ya instalada.
my ($old, $new) = map { pack 'n*', unpack 'C*', $_ } 'Geist SemiBold', 'Geist Drimitor';
$t{name} =~ s/\Q$old\E/$new/g;

sub sum { my $s = $_[0]; $s .= "\0" x (-length($s) % 4); unpack '%32N*', $s }
substr($t{head}, 8, 4) = "\0" x 4;
my ($dir, $data, $pos) = (substr($d, 0, 12), '', 12 + 16 * @tags); my $head;
for (@tags) {
    $head = $pos + length $data if $_ eq 'head';
    $dir .= pack 'a4N3', $_, sum($t{$_}), $pos + length $data, length $t{$_};
    $data .= $t{$_} . "\0" x (-length($t{$_}) % 4);
}
my $r = $dir . $data;
substr($r, $head + 8, 4) = pack 'N', (0xB1B0AFBA - sum($r)) & 0xFFFFFFFF;
open $f, '>:raw', $out or die "$out: $!"; print $f $r; close $f;
