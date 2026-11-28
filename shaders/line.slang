// Devand Engine - 3D Debug Wireframe Selection Box & Stylized Player Avatar Shader
import common;

[[vk::binding(0, 0)]] ConstantBuffer<FrameUniforms> uFrame;

struct VSInput {
    [[vk::location(0)]] float3 pos   : POSITION;
    [[vk::location(1)]] float4 color : COLOR0;
};

struct VSOutput {
    float4 clipPos : SV_Position;
    float4 color   : COLOR0;
};

[shader("vertex")]
VSOutput vsMain(VSInput inp) {
    VSOutput outv;
    outv.clipPos = mul(uFrame.viewProj, float4(inp.pos, 1.0));
    outv.color = inp.color;
    return outv;
}

[shader("fragment")]
float4 fsMain(VSOutput inp) : SV_Target0 {
    return inp.color;
}
