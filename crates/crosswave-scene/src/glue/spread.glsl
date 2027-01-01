// The console blurs six sizes of the glare, each half as large as the one before. Here they lie side by side in one
// texture: level 0 in columns 0..127, level 1 in 128..191 and so on.
int level_at(int column) {
    return 7 - int(floor(log2(255.5 - float(column))));
}

int level_start(int level) {
    return 256 - (256 >> level);
}

