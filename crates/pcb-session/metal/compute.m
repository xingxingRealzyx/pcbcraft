// The parent provides the fixed shader library and sized binary arrays over
// stdin. No document or project paths are accepted by this process.
#import <Metal/Metal.h>
#import <Foundation/Foundation.h>
static int fail(NSString *msg) { fprintf(stderr,"%s\n",msg.UTF8String); return 1; }
int main(void) {
    @autoreleasepool {
        uint32_t h[5];
        if (fread(h,sizeof(h),1,stdin)!=1 || h[0]>65536 || h[1]>1) return 2;
        const bool heat=h[1]==0;
        const size_t cols=h[2], rows=h[3], steps=h[4];
        const size_t size=cols*rows;
        if (!size || cols>1024 || rows>1024 || !steps || steps>50000) return 2;
        NSMutableData *source=[NSMutableData dataWithLength:h[0]];
        if (fread(source.mutableBytes,1,h[0],stdin)!=h[0]) return 2;
        id<MTLDevice> device=MTLCreateSystemDefaultDevice();
        if (!device) return fail(@"No Metal GPU");
        NSError *error=nil;
        NSString *src=[[NSString alloc] initWithData:source encoding:NSUTF8StringEncoding];
        id<MTLLibrary> lib=[device newLibraryWithSource:src options:nil error:&error];
        if (!lib) return fail(error.localizedDescription);
        id<MTLFunction> kernel=[lib newFunctionWithName:heat?@"thermal":@"near_field"];
        id<MTLComputePipelineState> ps=[device newComputePipelineStateWithFunction:kernel error:&error];
        if (!ps) return fail(error.localizedDescription);
        const size_t inputs=sizeof(float)*(heat?6*size:7*steps);
        const size_t init=sizeof(float)*size*(heat?1:3);
        id<MTLBuffer> a=[device newBufferWithLength:inputs options:MTLResourceStorageModeShared];
        id<MTLBuffer> b=[device newBufferWithLength:init options:MTLResourceStorageModeShared];
        id<MTLBuffer> c=[device newBufferWithLength:sizeof(float)*size options:MTLResourceStorageModeShared];
        if (!a || !b || !c || fread(a.contents,1,inputs,stdin)!=inputs) return 2;
        if (heat) memset(b.contents,0,init);
        else if (fread(b.contents,1,init,stdin)!=init) return 2;
        id<MTLCommandQueue> queue=[device newCommandQueue];
        if (!queue) return fail(@"Cannot create Metal command queue");
        const NSUInteger threads=MIN(128,ps.maxTotalThreadsPerThreadgroup);
        size_t count=heat?steps:1;
        for (size_t k=0;k<count;k+=256) {
            @autoreleasepool {
                id<MTLCommandBuffer> cmd=[queue commandBuffer];
                id<MTLComputeCommandEncoder> enc=[cmd computeCommandEncoder];
                if(!enc) return fail(@"Cannot create Metal command encoder");
                [enc setComputePipelineState:ps];
                [enc setBuffer:a offset:0 atIndex:0];
                [enc setBytes:heat?&h[2]:&h[4] length:heat?8:4 atIndex:3];
                for(size_t j=k;j<MIN(k+256,count);j++){
                    [enc setBuffer:b offset:0 atIndex:1];
                    [enc setBuffer:c offset:0 atIndex:2];
                    [enc dispatchThreads:MTLSizeMake(size,1,1) threadsPerThreadgroup:MTLSizeMake(threads,1,1)];
                    [enc memoryBarrierWithScope:MTLBarrierScopeBuffers];
                    id<MTLBuffer> t=b; b=c; c=t;
                }
                [enc endEncoding]; [cmd commit]; [cmd waitUntilCompleted];
                if (cmd.status!=MTLCommandBufferStatusCompleted) return fail(cmd.error.localizedDescription);
            }
        }
        fprintf(stderr,"%s\n",device.name.UTF8String);
        return fwrite(b.contents,sizeof(float),size,stdout)==size?0:3;
    }
}
