__exported import soma.scene;
import soma.camera;
import soma.channel;
import soma.tracer;

public struct DebugData
{
    public PinholeCamera camera;
    public uint2 resolution;
    public uint channel;
    public RWStructuredBuffer<uint4> pixels;
}

public void debugStage(SceneData scene, DebugData debug, uint2 pixel)
{
    if (any(pixel >= debug.resolution))
        return;
    Channel channel = Channel(debug.channel);
    Hit hit = closestHit(scene, cameraRay(debug.camera, float2(pixel) + 0.5));
    debug.pixels[pixel.y * debug.resolution.x + pixel.x] =
        hit.isFound ? channelValue(channel, surfacePoint(scene, hit)) : channelValueWithoutHit(channel);
}
