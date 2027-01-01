void shade() {
    color = fp(received()).col0;
    if (!(color.w > 0.0)) {
        discard;
    }
}
