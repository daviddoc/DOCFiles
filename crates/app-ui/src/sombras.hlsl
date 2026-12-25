// Los dos programas que ejecuta la tarjeta para dibujar egui. Van ya compilados en `vs.bin` y `ps.bin`: ver `herramientas/sombras.ps1`.
cbuffer C : register(b0) { float2 size; float2 none; };
Texture2D tex : register(t0);
SamplerState how : register(s0);

struct V { float4 at : SV_Position; float4 color : COLOR; float2 uv : TEXCOORD; };

V vs(float2 pos : POSITION, float2 uv : TEXCOORD, float4 color : COLOR) {
    V o;
    o.at = float4(2 * pos.x / size.x - 1, 1 - 2 * pos.y / size.y, 0, 1);
    o.color = color;
    o.uv = uv;
    return o;
}

// egui mezcla los colores tal como se guardan, sin pasarlos a luz. Un poco de ruido evita las bandas en los degradados.
float4 ps(V i) : SV_Target {
    float4 c = i.color * tex.Sample(how, i.uv);
    float n = frac(52.9829189 * frac(dot(i.at.xy, float2(0.06711056, 0.00583715))));
    c.rgb += (n - 0.5) * 0.95 / 255;
    return c;
}
