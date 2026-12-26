// The renderer's one vertex shader and three pixel shaders, for shader model 4: an Xbox One gives
// apps feature level 10.1. Colors are premultiplied throughout.

cbuffer Surface : register(b0) {
    // Two over the surface's size in pixels.
    float2 view;
    float2 unused;
};

Texture2D picture : register(t0);
Texture2D<float> atlas : register(t1);
SamplerState linear_clamp : register(s0);

struct Corner {
    float2 pos : POSITION;
    float2 uv : TEXCOORD0;
    float2 mask : TEXCOORD1;
    float4 color : COLOR0;
};

struct Pixel {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
    float2 mask : TEXCOORD1;
    float4 color : COLOR0;
};

Pixel vertex(Corner c) {
    Pixel p;
    p.at = float4(c.pos.x * view.x - 1.0, 1.0 - c.pos.y * view.y, 0.0, 1.0);
    p.uv = c.uv;
    p.mask = c.mask;
    p.color = c.color;
    return p;
}

float4 coverage(Pixel p) : SV_Target {
    return p.color * atlas.Sample(linear_clamp, p.mask);
}

float4 picture_fill(Pixel p) : SV_Target {
    return p.color * picture.Sample(linear_clamp, p.uv);
}

float4 picture_masked(Pixel p) : SV_Target {
    return p.color * picture.Sample(linear_clamp, p.uv) * atlas.Sample(linear_clamp, p.mask);
}
