#version 300 es
precision highp float;
uniform highp sampler2D ahead;
uniform float weight;
out vec4 pixel;
void main() {
    pixel = vec4(texelFetch(ahead, ivec2(gl_FragCoord.xy), 0).rgb, weight);
}
