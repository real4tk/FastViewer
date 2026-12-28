// HDR to SDR on the video device, for drivers whose video processor can't do it (it then clips PQ / HLG pictures as
// if they were ordinary video: flat and pale). A full-screen triangle reads the decoded 10-bit picture's two planes
// (luma, chroma), turns BT.2020 YCbCr into light (PQ: absolute nits; HLG: scene light through a 1000-nit display's
// OOTF), maps BT.2020 colours to BT.709, keeps everything up to SDR white (203 nits, BT.2408) as it is with a smooth
// roll-off of the highlights above it (to the file's MaxCLL), and writes sRGB BGRA. The video processor then scales
// and turns that picture like any other.
use crate::mf::{Format, Sub, VDev};
use crate::util;

use windows::{
    Win32::Graphics::{
        Direct3D::{Fxc::*, *},
        Direct3D11::*,
        Dxgi::Common::*,
    },
    core::*,
};

const HLSL: &str = r#"
Texture2D<float> Y : register(t0);
Texture2D<float2> UV : register(t1);
SamplerState S : register(s0);
cbuffer C : register(b0) { float hlg; float peak; float bits8; float pad; };
struct V { float4 p : SV_Position; float2 t : TEXCOORD; };
V vs(uint id : SV_VertexID) {
    V o;
    float2 t = float2((id << 1) & 2, id & 2);
    o.t = t;
    o.p = float4(t * float2(2, -2) + float2(-1, 1), 0, 1);
    return o;
}
float3 pq_nits(float3 e) {
    const float m1 = 0.1593017578125, m2 = 78.84375, c1 = 0.8359375, c2 = 18.8515625, c3 = 18.6875;
    float3 p = pow(max(e, 0), 1.0 / m2);
    return 10000.0 * pow(max(p - c1, 0) / (c2 - c3 * p), 1.0 / m1);
}
float3 hlg_nits(float3 e) {
    const float a = 0.17883277, b = 0.28466892, c = 0.55991073;
    float3 l = e <= 0.5 ? e * e / 3.0 : (exp((e - c) / a) + b) / 12.0;
    float ys = dot(l, float3(0.2627, 0.6780, 0.0593));
    return 1000.0 * l * pow(max(ys, 1e-6), 0.2);
}
float roll(float L, float W) {
    // up to 0.75 of SDR white unchanged; above it extended Reinhard: slope 1 at the knee, exactly 1.0 at the peak
    const float k = 0.75, m = 1.0 - k;
    if (L <= k) return L;
    float t = (L - k) / m;
    float T = max((W - k) / m, 1e-3);
    return k + m * min(t * (1.0 + t / (T * T)) / (1.0 + t), 1.0);
}
float4 ps(V i) : SV_Target {
    float y = Y.Sample(S, i.t);
    float2 uv = UV.Sample(S, i.t);
    // studio range: 8-bit levels, or 10-bit levels in the top bits of 16 (P010)
    float s = bits8 > 0.5 ? 1.0 : 65535.0 / 65472.0;
    y = (y * s - 16.0 / 255.0) * (255.0 / 219.0);
    uv = (uv * s - 128.0 / 255.0) * (255.0 / 224.0);
    float3 e = saturate(float3(y + 1.4746 * uv.y, y - 0.16455 * uv.x - 0.57135 * uv.y, y + 1.8814 * uv.x));
    float3 n = hlg > 0.5 ? hlg_nits(e) : pq_nits(e);
    float3x3 M = { 1.6605, -0.5876, -0.0728, -0.1246, 1.1329, -0.0083, -0.0182, -0.1006, 1.1187 };
    float3 x = max(mul(M, n) / 203.0, 0);
    float L = dot(x, float3(0.2126, 0.7152, 0.0722));
    if (L > 0) x *= roll(L, max(peak / 203.0, 1.0)) / L;
    x = saturate(x);
    float3 o = x <= 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1.0 / 2.4) - 0.055;
    return float4(o, 1);
}
"#;

fn compile(entry: &str, target: &str) -> Option<Vec<u8>> {
    unsafe {
        let mut code = None;
        let mut err = None;
        let e = std::ffi::CString::new(entry).ok()?;
        let t = std::ffi::CString::new(target).ok()?;
        let r = D3DCompile(HLSL.as_ptr() as *const _, HLSL.len(), PCSTR::null(), None, None, PCSTR(e.as_ptr() as *const u8), PCSTR(t.as_ptr() as *const u8), D3DCOMPILE_OPTIMIZATION_LEVEL3, 0, &mut code, Some(&mut err));
        if r.is_err() {
            let msg = err.map(|b: ID3DBlob| String::from_utf8_lossy(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize())).to_string()).unwrap_or_default();
            util::log(&format!("tonemap: shader {entry} did not compile: {r:?} {msg}"));
            return None;
        }
        let b = code?;
        Some(std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec())
    }
}

struct Shaders {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    samp: ID3D11SamplerState,
}
unsafe impl Send for Shaders {}
unsafe impl Sync for Shaders {}

/// The shaders on the (one) video device, made once.
fn shaders(d: &VDev) -> Option<&'static Shaders> {
    // per device (a lost graphics card brings a new one: its shaders are made again)
    static S: std::sync::Mutex<Option<(usize, Option<&'static Shaders>)>> = std::sync::Mutex::new(None);
    let key = windows::core::Interface::as_raw(&d.d3d) as usize;
    let mut g = S.lock().unwrap();
    if let Some((k, s)) = *g {
        if k == key {
            return s;
        }
    }
    let made = (|| unsafe {
        let t0 = std::time::Instant::now();
        let (v, p) = (compile("vs", "vs_4_0")?, compile("ps", "ps_4_0")?);
        let mut vs = None;
        let mut ps = None;
        d.d3d.CreateVertexShader(&v, None, Some(&mut vs)).ok()?;
        d.d3d.CreatePixelShader(&p, None, Some(&mut ps)).ok()?;
        let sd = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut samp = None;
        d.d3d.CreateSamplerState(&sd, Some(&mut samp)).ok()?;
        util::log(&format!("tonemap: shaders ready in {:.1} ms", t0.elapsed().as_secs_f64() * 1000.0));
        Some(Shaders { vs: vs?, ps: ps?, samp: samp? })
    })()
    .map(|s| &*Box::leak(Box::new(s)));
    *g = Some((key, made));
    made
}

/// One stream's tone mapping: the SDR picture it writes (decoded size), and the planes' views per decoded texture.
pub struct Tone {
    own: ID3DDeviceContextState,
    pub out: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    cb: ID3D11Buffer,
    views: Vec<(usize, ID3D11ShaderResourceView, ID3D11ShaderResourceView)>,
    bits8: bool,
}
unsafe impl Send for Tone {}

/// A drawing state of its own for `Tone::run`. The window draws with the same device on another thread: a clip it left
/// set cut parts out of the picture, and what is set here would reach its drawing (found with the crop panel's shader,
/// 27 Dec 2026).
fn own_state(d: &VDev) -> Option<ID3DDeviceContextState> {
    unsafe {
        let d1: ID3D11Device1 = d.d3d.cast().ok()?;
        let mut st = None;
        d1.CreateDeviceContextState(0, &[d.d3d.GetFeatureLevel()], D3D11_SDK_VERSION, &ID3D11Device::IID, None, Some(&mut st)).ok()?;
        st
    }
}

impl Tone {
    /// For an HDR picture (PQ or HLG): None if the shaders or textures can't be made (the old clipped look then).
    pub fn new(d: &VDev, f: &Format, hlg: bool) -> Option<Tone> {
        if f.sub == Sub::Bgra {
            return None;
        }
        shaders(d)?;
        unsafe {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: f.tex_w,
                Height: f.tex_h,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
                ..Default::default()
            };
            let mut out = None;
            d.d3d.CreateTexture2D(&desc, None, Some(&mut out)).ok()?;
            let out = out?;
            let mut rtv = None;
            d.d3d.CreateRenderTargetView(&out, None, Some(&mut rtv)).ok()?;
            let peak = if f.max_cll > 0 { f.max_cll as f32 } else { 1000.0 };
            let data: [f32; 4] = [if hlg { 1.0 } else { 0.0 }, peak, if f.sub == Sub::Nv12 { 1.0 } else { 0.0 }, 0.0];
            let bd = D3D11_BUFFER_DESC { ByteWidth: 16, Usage: D3D11_USAGE_IMMUTABLE, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            let init = D3D11_SUBRESOURCE_DATA { pSysMem: data.as_ptr() as *const _, ..Default::default() };
            let mut cb = None;
            d.d3d.CreateBuffer(&bd, Some(&init), Some(&mut cb)).ok()?;
            Some(Tone { own: own_state(d)?, out, rtv: rtv?, cb: cb?, views: Vec::new(), bits8: f.sub == Sub::Nv12 })
        }
    }

    fn views(&mut self, d: &VDev, src: &ID3D11Texture2D) -> Option<(ID3D11ShaderResourceView, ID3D11ShaderResourceView)> {
        let key = src.as_raw() as usize;
        if let Some((_, a, b)) = self.views.iter().find(|(k, ..)| *k == key) {
            return Some((a.clone(), b.clone()));
        }
        unsafe {
            let (fy, fuv) = if self.bits8 { (DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM) } else { (DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_R16G16_UNORM) };
            let mk = |fmt: DXGI_FORMAT| -> Option<ID3D11ShaderResourceView> {
                let sd = D3D11_SHADER_RESOURCE_VIEW_DESC {
                    Format: fmt,
                    ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: 1 } },
                };
                let mut v = None;
                d.d3d.CreateShaderResourceView(src, Some(&sd), Some(&mut v)).ok()?;
                v
            };
            let (a, b) = (mk(fy)?, mk(fuv)?);
            self.views.push((key, a.clone(), b.clone()));
            Some((a, b))
        }
    }

    /// Draws `src` (the decoded picture) into `self.out` as SDR. False if it couldn't (no shader views).
    pub fn run(&mut self, d: &VDev, src: &ID3D11Texture2D, w: u32, h: u32) -> bool {
        let Some(sh) = shaders(d) else { return false };
        let Some((vy, vuv)) = self.views(d, src) else { return false };
        unsafe {
            let _g = d.lock();
            let c = &d.ctx;
            let Ok(c1) = c.cast::<ID3D11DeviceContext1>() else { return false };
            let mut theirs = None;
            c1.SwapDeviceContextState(&self.own, Some(&mut theirs));
            c.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: w as f32, Height: h as f32, MinDepth: 0.0, MaxDepth: 1.0 }]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&sh.vs, None);
            c.PSSetShader(&sh.ps, None);
            c.PSSetShaderResources(0, Some(&[Some(vy), Some(vuv)]));
            c.PSSetSamplers(0, Some(&[Some(sh.samp.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.cb.clone())]));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(None, None);
            c1.SwapDeviceContextState(theirs.as_ref(), None);
        }
        true
    }
}

#[cfg(test)]
mod own_state_tests {
    use super::*;
    use crate::mf::dev;
    use windows::Win32::Foundation::RECT;

    /// The window's clip must not cut the toned picture, and its own drawing state must be as it was after.
    #[test]
    fn hdr_step_leaves_the_windows_drawing_state_alone() {
        let Some(d) = dev() else { println!("no graphics card: nothing tested"); return };
        let (w, h) = (64u32, 48u32);
        unsafe {
            let mk = |fmt: DXGI_FORMAT, bind: u32, px: Option<&[u8]>, pitch: u32| {
                let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: fmt, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind, ..Default::default() };
                let init = px.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as *const _, SysMemPitch: pitch, SysMemSlicePitch: 0 });
                let mut t = None;
                d.d3d.CreateTexture2D(&desc, init.as_ref().map(|i| i as *const _), Some(&mut t)).unwrap();
                t.unwrap()
            };
            // a grey 8-bit picture: luma 126, no colour
            let nv = vec![126u8; (w * h) as usize].into_iter().chain(vec![128u8; (w * h / 2) as usize]).collect::<Vec<u8>>();
            let src = mk(DXGI_FORMAT_NV12, D3D11_BIND_SHADER_RESOURCE.0 as u32, Some(&nv), w);
            let other = mk(DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_RENDER_TARGET.0 as u32, None, 0);
            let f = Format { sub: Sub::Nv12, tex_w: w, tex_h: h, crop: RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }, par: (1, 1), rotation: 0, fps: 30.0, color: DXGI_COLOR_SPACE_TYPE(0), hdr: true, hdr_color: None, max_cll: 0, max_fall: 0, max_master: 0, duration: 1.0 };
            let mut tone = Tone::new(d, &f, false).unwrap();
            d.ctx.ClearRenderTargetView(&tone.rtv, &[0.0, 0.0, 1.0, 1.0]);
            let mut rt = None;
            d.d3d.CreateRenderTargetView(&other, None, Some(&mut rt)).unwrap();
            let rt = rt.unwrap();
            // the window's state: a clip of 10 x 10
            let mut rs = None;
            d.d3d.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut rs)).unwrap();
            d.ctx.RSSetState(rs.as_ref());
            d.ctx.RSSetScissorRects(Some(&[RECT { left: 0, top: 0, right: 10, bottom: 10 }]));
            d.ctx.OMSetRenderTargets(Some(&[Some(rt.clone())]), None);
            assert!(tone.run(d, &src, w, h));
            let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, ..Default::default() };
            let mut st = None;
            d.d3d.CreateTexture2D(&desc, None, Some(&mut st)).unwrap();
            let st = st.unwrap();
            d.ctx.CopyResource(&st, &tone.out);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            d.ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m)).unwrap();
            let mut missing = 0;
            for y in 0..h as usize {
                let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize) as *const u32, w as usize);
                missing += row.iter().filter(|&&p| p & 0xFF_FFFF == 0x0000FF).count();
            }
            d.ctx.Unmap(&st, 0);
            assert_eq!(missing, 0, "pixels the shader never reached");
            let mut now = [None];
            d.ctx.OMGetRenderTargets(Some(&mut now), None);
            assert_eq!(now[0].as_ref().map(|v| v.as_raw()), Some(rt.as_raw()), "the window's target is no longer set");
            let mut vs = None;
            d.ctx.VSGetShader(&mut vs, None, None);
            assert!(vs.is_none(), "the step's shader is still set for the window's drawing");
        }
    }
}
