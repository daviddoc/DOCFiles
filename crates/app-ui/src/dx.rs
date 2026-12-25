//! Dibuja lo de egui con Direct3D 11, que esta en todos los Windows que admitimos. Sin tarjeta grafica lo hace el propio Windows por
//! software (WARP): maquinas virtuales y escritorio remoto.

use std::collections::HashMap;
use std::mem::size_of;

use egui::epaint::{ImageDelta, Primitive, Vertex};
use egui::{ClippedPrimitive, ImageData, TextureFilter, TextureId, TextureOptions, TextureWrapMode, TexturesDelta};
use windows::core::{s, Interface, Result, HRESULT};
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{D3D11_SRV_DIMENSION_TEXTURE2D, D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// Lo que admite cualquier tarjeta con ese nivel.
pub const SIDE: usize = 8192;

struct Tex {
    tex: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: [u32; 2],
    how: TextureOptions,
}

pub struct Painter {
    dev: ID3D11Device,
    cx: ID3D11DeviceContext,
    chain: IDXGISwapChain1,
    to: Option<ID3D11RenderTargetView>,
    size: [u32; 2],
    fixed: ID3D11Buffer,
    /// Los vertices y los indices de un fotograma, y cuantos caben.
    verts: (Option<ID3D11Buffer>, usize),
    index: (Option<ID3D11Buffer>, usize),
    samplers: Vec<(TextureOptions, ID3D11SamplerState)>,
    texs: HashMap<TextureId, Tex>,
    name: String,
}

fn made<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| windows::core::Error::from_hresult(HRESULT(0x8000_4005_u32 as i32)))
}

/// Se ha perdido la tarjeta: se ha actualizado su controlador, o se ha reiniciado.
pub fn lost(e: &windows::core::Error) -> bool {
    [DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DRIVER_INTERNAL_ERROR].contains(&e.code())
}

fn device(kind: D3D_DRIVER_TYPE) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut dev, mut cx) = (None, None);
    let levels: [D3D_FEATURE_LEVEL; 3] = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    // SAFETY: los punteros de salida son de variables de aqui.
    unsafe { D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_SINGLETHREADED, Some(&levels), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut cx))? };
    Ok((made(dev)?, made(cx)?))
}

impl Drop for Painter {
    fn drop(&mut self) {
        // Una ventana no admite otra cadena de imagenes hasta que la de antes se suelta de verdad, y Direct3D lo deja para luego.
        self.to = None;
        // SAFETY: nadie va a dibujar ya con ella.
        unsafe {
            self.cx.ClearState();
            self.cx.Flush();
        }
    }
}

impl Painter {
    /// `soft`: sin la tarjeta, aunque la haya.
    pub fn new(win: HWND, size: [u32; 2], soft: bool) -> Result<Self> {
        let (dev, cx) = if soft { device(D3D_DRIVER_TYPE_WARP)? } else { device(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| device(D3D_DRIVER_TYPE_WARP))? };
        let size = size.map(|n| n.max(1));
        // SAFETY: llamadas de COM con estructuras completas que viven hasta que vuelven, y una ventana que vive mas que esto.
        unsafe {
            let card = dev.cast::<IDXGIDevice1>()?.GetAdapter()?;
            let d = card.GetDesc()?;
            let name = String::from_utf16_lossy(&d.Description).trim_end_matches('\0').to_string();
            let f: IDXGIFactory2 = card.GetParent()?;
            let c = DXGI_SWAP_CHAIN_DESC1 {
                Width: size[0],
                Height: size[1],
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let chain = f.CreateSwapChainForHwnd(&dev, win, &c, None, None)?;
            // Que Alt+Intro no la ponga a pantalla completa: aqui es otra cosa.
            let _ = f.MakeWindowAssociation(win, DXGI_MWA_NO_ALT_ENTER | DXGI_MWA_NO_WINDOW_CHANGES);
            // Un solo fotograma en espera: lo que se escribe se ve antes.
            let _ = dev.cast::<IDXGIDevice1>()?.SetMaximumFrameLatency(1);

            let (mut vs, mut ps, mut look, mut fixed, mut mix, mut flat) = (None, None, None, None, None, None);
            let code = include_bytes!("vs.bin");
            dev.CreateVertexShader(code, None, Some(&mut vs))?;
            dev.CreatePixelShader(include_bytes!("ps.bin"), None, Some(&mut ps))?;
            let part = |name, format, at| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, Format: format, AlignedByteOffset: at, InputSlotClass: D3D11_INPUT_PER_VERTEX_DATA, ..Default::default() };
            dev.CreateInputLayout(&[part(s!("POSITION"), DXGI_FORMAT_R32G32_FLOAT, 0), part(s!("TEXCOORD"), DXGI_FORMAT_R32G32_FLOAT, 8), part(s!("COLOR"), DXGI_FORMAT_R8G8B8A8_UNORM, 16)], code, Some(&mut look))?;
            dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut fixed))?;
            let mut b = D3D11_BLEND_DESC::default();
            b.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_ONE, DestBlend: D3D11_BLEND_INV_SRC_ALPHA, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_INV_DEST_ALPHA, DestBlendAlpha: D3D11_BLEND_ONE, BlendOpAlpha: D3D11_BLEND_OP_ADD, RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8 };
            dev.CreateBlendState(&b, Some(&mut mix))?;
            dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut flat))?;
            // Nada de esto cambia: se pone una vez.
            cx.VSSetShader(&made(vs)?, None);
            cx.PSSetShader(&made(ps)?, None);
            cx.IASetInputLayout(&made(look)?);
            cx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            cx.RSSetState(&made(flat)?);
            cx.OMSetBlendState(&made(mix)?, None, u32::MAX);
            let fixed = made(fixed)?;
            cx.VSSetConstantBuffers(0, Some(&[Some(fixed.clone())]));
            Ok(Self { dev, cx, chain, to: None, size, fixed, verts: (None, 0), index: (None, 0), samplers: Vec::new(), texs: HashMap::new(), name })
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn resize(&mut self, size: [u32; 2]) -> Result<()> {
        if size == self.size || size.contains(&0) {
            return Ok(());
        }
        // Nadie puede estar usando los de antes.
        self.to = None;
        // SAFETY: ya no queda ninguna referencia a ellos.
        unsafe {
            self.cx.OMSetRenderTargets(None, None);
            self.chain.ResizeBuffers(0, size[0], size[1], DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
        }
        self.size = size;
        Ok(())
    }

    /// Dibuja y lo enseña. Espera al refresco de la pantalla.
    pub fn paint(&mut self, ppp: f32, back: [f32; 4], list: &[ClippedPrimitive], tex: &TexturesDelta) -> Result<()> {
        for (id, v) in &tex.set {
            for d in v {
                self.set(*id, d)?;
            }
        }
        let [w, h] = self.size;
        let meshes = || list.iter().filter_map(|p| if let Primitive::Mesh(m) = &p.primitive { Some((p.clip_rect, m)) } else { None }).filter(|m| !m.1.indices.is_empty());
        let (nv, ni) = meshes().fold((0, 0), |(v, i), (_, m)| (v + m.vertices.len(), i + m.indices.len()));
        // SAFETY: cada copia cabe en su hueco, que se acaba de pedir de ese tamaño, y lo prestado se devuelve antes de dibujar.
        unsafe {
            if self.to.is_none() {
                let t: ID3D11Texture2D = self.chain.GetBuffer(0)?;
                self.dev.CreateRenderTargetView(&t, None, Some(&mut self.to))?;
            }
            // Al enseñar un fotograma se suelta: hay que ponerlo en cada uno.
            self.cx.OMSetRenderTargets(Some(&[self.to.clone()]), None);
            self.cx.ClearRenderTargetView(self.to.as_ref().unwrap(), &back);
            self.cx.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            self.cx.UpdateSubresource(&self.fixed, 0, None, [w as f32 / ppp, h as f32 / ppp, 0.0, 0.0].as_ptr().cast(), 0, 0);
            if ni > 0 {
                let (v, i) = (room(&self.dev, &mut self.verts, nv * size_of::<Vertex>(), D3D11_BIND_VERTEX_BUFFER)?, room(&self.dev, &mut self.index, ni * 4, D3D11_BIND_INDEX_BUFFER)?);
                let (mut mv, mut mi) = (D3D11_MAPPED_SUBRESOURCE::default(), D3D11_MAPPED_SUBRESOURCE::default());
                self.cx.Map(&v, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mv))?;
                if let Err(e) = self.cx.Map(&i, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mi)) {
                    self.cx.Unmap(&v, 0);
                    return Err(e);
                }
                let (mut pv, mut pi) = (mv.pData.cast::<Vertex>(), mi.pData.cast::<u32>());
                for (_, m) in meshes() {
                    std::ptr::copy_nonoverlapping(m.vertices.as_ptr(), pv, m.vertices.len());
                    std::ptr::copy_nonoverlapping(m.indices.as_ptr(), pi, m.indices.len());
                    (pv, pi) = (pv.add(m.vertices.len()), pi.add(m.indices.len()));
                }
                self.cx.Unmap(&v, 0);
                self.cx.Unmap(&i, 0);
                self.cx.IASetVertexBuffers(0, 1, Some(&Some(v)), Some(&(size_of::<Vertex>() as u32)), Some(&0));
                self.cx.IASetIndexBuffer(&i, DXGI_FORMAT_R32_UINT, 0);
            }
            let (mut at, mut from, mut now) = (0, 0, None);
            for (clip, m) in meshes() {
                let px = |v: f32, max: u32| (v * ppp).round().clamp(0.0, max as f32) as i32;
                let r = RECT { left: px(clip.min.x, w), top: px(clip.min.y, h), right: px(clip.max.x, w), bottom: px(clip.max.y, h) };
                let n = m.indices.len() as u32;
                if let Some(how) = self.texs.get(&m.texture_id).filter(|_| r.right > r.left && r.bottom > r.top).map(|t| t.how) {
                    if now != Some(m.texture_id) {
                        now = Some(m.texture_id);
                        let s = self.sampler(how)?;
                        self.cx.PSSetSamplers(0, Some(&[Some(s)]));
                        self.cx.PSSetShaderResources(0, Some(&[Some(self.texs[&m.texture_id].view.clone())]));
                    }
                    self.cx.RSSetScissorRects(Some(&[r]));
                    self.cx.DrawIndexed(n, from, at);
                }
                (at, from) = (at + m.vertices.len() as i32, from + n);
            }
            self.cx.PSSetShaderResources(0, Some(&[None]));
        }
        for id in &tex.free {
            self.texs.remove(id);
        }
        // SAFETY: la cadena es nuestra.
        unsafe { self.chain.Present(1, DXGI_PRESENT(0)) }.ok()
    }

    fn sampler(&mut self, o: TextureOptions) -> Result<ID3D11SamplerState> {
        if let Some(s) = self.samplers.iter().find(|s| s.0 == o) {
            return Ok(s.1.clone());
        }
        let near = |f| f == TextureFilter::Nearest;
        let filter = match (near(o.minification), near(o.magnification)) {
            (true, true) => D3D11_FILTER_MIN_MAG_MIP_POINT,
            (true, false) => D3D11_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT,
            (false, true) => D3D11_FILTER_MIN_LINEAR_MAG_MIP_POINT,
            (false, false) if o.mipmap_mode == Some(TextureFilter::Linear) => D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            (false, false) => D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
        };
        let wrap = match o.wrap_mode {
            TextureWrapMode::ClampToEdge => D3D11_TEXTURE_ADDRESS_CLAMP,
            TextureWrapMode::Repeat => D3D11_TEXTURE_ADDRESS_WRAP,
            TextureWrapMode::MirroredRepeat => D3D11_TEXTURE_ADDRESS_MIRROR,
        };
        let d = D3D11_SAMPLER_DESC { Filter: filter, AddressU: wrap, AddressV: wrap, AddressW: wrap, ComparisonFunc: D3D11_COMPARISON_NEVER, MaxAnisotropy: 1, MaxLOD: D3D11_FLOAT32_MAX, ..Default::default() };
        let mut s = None;
        // SAFETY: la descripcion esta completa.
        unsafe { self.dev.CreateSamplerState(&d, Some(&mut s))? };
        let s = made(s)?;
        self.samplers.push((o, s.clone()));
        Ok(s)
    }

    fn set(&mut self, id: TextureId, d: &ImageDelta) -> Result<()> {
        let ImageData::Color(img) = &d.image;
        let [w, h] = img.resolution().map(|n| n as u32);
        if w == 0 || h == 0 {
            return Ok(());
        }
        let data = img.pixels().as_ptr().cast();
        // Un trozo de una que ya esta, o entera del mismo tamaño que la de antes, como en un video.
        let mips = d.options.mipmap_mode.is_some();
        if let Some(t) = self.texs.get_mut(&id) {
            let [x, y] = d.pos.unwrap_or_default().map(|n| n as u32);
            if (d.pos.is_some() || t.size == [w, h] && !mips && t.how.mipmap_mode.is_none()) && x + w <= t.size[0] && y + h <= t.size[1] {
                t.how = d.options;
                let b = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
                // SAFETY: el trozo cabe en la textura, y los datos son `w * h` puntos de cuatro bytes.
                unsafe { self.cx.UpdateSubresource(&t.tex, 0, Some(&b), data, w * 4, 0) };
                return Ok(());
            }
        }
        if d.pos.is_some() {
            return Ok(());
        }
        let mut t = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        if mips {
            t.MipLevels = 0;
            t.BindFlags |= D3D11_BIND_RENDER_TARGET.0 as u32;
            t.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32;
        }
        let first = D3D11_SUBRESOURCE_DATA { pSysMem: data, SysMemPitch: w * 4, SysMemSlicePitch: 0 };
        let (mut tex, mut view) = (None, None);
        // SAFETY: los datos son `w * h` puntos de cuatro bytes, y se copian antes de volver.
        unsafe {
            self.dev.CreateTexture2D(&t, (!mips).then_some(&first as *const _), Some(&mut tex))?;
            let tex = made(tex)?;
            let v = D3D11_SHADER_RESOURCE_VIEW_DESC { Format: t.Format, ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D, Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: u32::MAX } } };
            self.dev.CreateShaderResourceView(&tex, Some(&v), Some(&mut view))?;
            let view = made(view)?;
            if mips {
                self.cx.UpdateSubresource(&tex, 0, None, data, w * 4, 0);
                self.cx.GenerateMips(&view);
            }
            self.texs.insert(id, Tex { tex, view, size: [w, h], how: d.options });
        }
        Ok(())
    }
}

/// Un hueco donde quepan esos bytes. Se queda para el fotograma siguiente, salvo que sobre mucho.
fn room(dev: &ID3D11Device, b: &mut (Option<ID3D11Buffer>, usize), bytes: usize, bind: D3D11_BIND_FLAG) -> Result<ID3D11Buffer> {
    if b.1 < bytes || b.1 > bytes * 8 && b.1 > 1 << 20 {
        let n = bytes.next_power_of_two().max(64 << 10);
        *b = (None, 0);
        // SAFETY: la descripcion esta completa.
        unsafe { dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: n as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: bind.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut b.0))? };
        b.1 = n;
    }
    made(b.0.clone())
}
