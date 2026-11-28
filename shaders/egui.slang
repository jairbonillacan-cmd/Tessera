// Devand Engine - egui Vulkan 1.3 Dynamic Rendering Shader

[[vk::binding(0, 0)]] Sampler2D uTexture;

struct EguiPush {
    float2 screenSize;
};
[[vk::push_constant]] EguiPush pc;

struct VSInput {
    [[vk::location(0)]] float2 pos   : POSITION;
    [[vk::location(1)]] float2 uv    : TEXCOORD0;
    [[vk::location(2)]] float4 color : COLOR0; // UNORM sRGB vertex color from egui
};

struct VSOutput {
    float4 clipPos : SV_Position;
    float2 uv      : TEXCOORD0;
    float4 color   : COLOR0;
};

float3 srgbToLinear(float3 c) {
    float3 lo = c / 12.92;
    float3 hi = pow((c + 0.055) / 1.055, 2.4);
    return lerp(lo, hi, step(0.04045, c));
}

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    float2 ndc = float2(
        2.0 * inp.pos.x / pc.screenSize.x - 1.0,
        2.0 * inp.pos.y / pc.screenSize.y - 1.0
    );
    outv.clipPos = float4(ndc, 0.0, 1.0);
    outv.uv = inp.uv;
    // egui delivers premultiplied sRGB vertex colors; un-premultiply before sRGB->linear
    float a = inp.color.a;
    float3 straight = (a > 0.0001) ? clamp(inp.color.rgb / a, 0.0, 1.0) : float3(0.0, 0.0, 0.0);
    outv.color = float4(srgbToLinear(straight) * a, a);
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    float4 tex = uTexture.Sample(inp.uv);
    return inp.color * tex;
}
