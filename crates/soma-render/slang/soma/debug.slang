__exported import soma.camera;
__exported import soma.film;
__exported import soma.scene;
__exported import soma.view;
import soma.channel;
import soma.texture;
import soma.tracer;

public extern struct SceneTexture : ITexture = Checker;

public struct DebugData
{
    public uint channel;
    public RWStructuredBuffer<uint4> pixels;
}

public void debugStage(SceneData scene, Frame frame, DebugData debug, uint2 pixel)
{
    if (!frame.contains(pixel))
        return;
    Channel channel = Channel(debug.channel);
    Ray ray = cameraRay(frame.camera, float2(frame.imagePixel(pixel)) + 0.5);
    Hit hit = closestHit(scene, ray);
    debug.pixels[frame.indexInRegion(pixel)] = hit.isFound
        ? channelValue<SceneTexture>(channel, scene, surfacePoint(scene, hit, ray.direction))
        : channelValueWithoutHit(channel);
}

public void viewStage(SceneData scene, Frame frame, ViewSettings settings, Film film, uint2 pixel)
{
    addViewSample<SceneTexture>(scene, frame, settings, film, pixel);
}
