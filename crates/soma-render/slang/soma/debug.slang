__exported import soma.scene;
import soma.camera;
import soma.channel;
import soma.tracer;

public struct DebugData
{
    public PinholeCamera camera;
    public uint2 regionOffset;
    public uint2 regionSize;
    public uint channel;
    public RWStructuredBuffer<uint4> pixels;
}

public void debugStage(SceneData scene, DebugData debug, uint2 pixel)
{
    if (any(pixel >= debug.regionSize))
        return;
    Channel channel = Channel(debug.channel);
    Ray ray = cameraRay(debug.camera, float2(debug.regionOffset + pixel) + 0.5);
    Hit hit = closestHit(scene, ray);
    debug.pixels[pixel.y * debug.regionSize.x + pixel.x] = hit.isFound
        ? channelValue(channel, surfacePoint(scene, hit, ray.direction))
        : channelValueWithoutHit(channel);
}
